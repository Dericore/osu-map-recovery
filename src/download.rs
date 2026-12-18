use crate::{
    control::{Control, Interrupted},
    history, library,
    model::{Destination, Emit, Event, Mapset, RowState},
};
use anyhow::{Context, Result, bail};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MIRRORS: [&str; 5] = [
    "https://mirror.hinamizawa.ai/api/v1/hinai/d/",
    "https://catboy.best/d/",
    "https://osu.direct/api/d/",
    "https://nerinyan.moe/d/",
    "https://nekoha.moe/api4/download/",
];

#[derive(Debug)]
struct RemoteStatus {
    code: u16,
    retry_after: u64,
}
impl std::fmt::Display for RemoteStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mirror returned HTTP {}", self.code)
    }
}
impl std::error::Error for RemoteStatus {}

struct Partial(PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

async fn transfer(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    id: u64,
    control: &Control,
    emit: &Emit,
    session: Option<&str>,
) -> Result<()> {
    let mut req = client.get(url);
    if let Some(cookie) = session {
        req = req
            .header("Cookie", format!("osu_session={cookie}"))
            .header("Referer", format!("https://osu.ppy.sh/beatmapsets/{id}"));
    }
    let mut response = tokio::time::timeout(Duration::from_secs(20), control.interruptible(id, req.send())).await.map_err(|_| anyhow::anyhow!("Mirror request timed out."))???;
    if session.is_some() && response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|ct| ct.contains("text/html")) {
        bail!("osu_session cookie expired or invalid.")
    }
    if !response.status().is_success() {
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|h| h.to_str().ok())
            .and_then(|h| {
                h.parse::<u64>().ok().or_else(|| {
                    httpdate::parse_http_date(h)
                        .ok()
                        .and_then(|t| t.duration_since(std::time::SystemTime::now()).ok())
                        .map(|d| d.as_secs() + 1)
                })
            })
            .unwrap_or(60);
        return Err(RemoteStatus {
            code: response.status().as_u16(),
            retry_after: retry,
        }
        .into());
    }
    let total = response.content_length();
    if total.is_some_and(|size| size > 2 * 1024 * 1024 * 1024) {
        bail!("Archive exceeds 2 GB limit.")
    }
    let mut file = File::create(path)?;
    let mut bytes = 0u64;
    let mut last = Instant::now();
    emit(Event::Progress { id, bytes, total });
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(15), control.interruptible(id, response.chunk())).await.map_err(|_| anyhow::anyhow!("Download stalled."))??? {
        control.check(id)?;
        bytes += chunk.len() as u64;
        if bytes > 2 * 1024 * 1024 * 1024 {
            bail!("Archive exceeds 2 GB limit.")
        }
        file.write_all(&chunk)?;
        if last.elapsed() >= Duration::from_millis(150) {
            emit(Event::Progress { id, bytes, total });
            last = Instant::now();
        }
    }
    if total.is_some_and(|expected| expected != bytes) {
        bail!("Download ended early.")
    }
    file.sync_all()?;
    drop(file);
    unwrap_multipart_osz(path)?;
    emit(Event::Progress { id, bytes, total });
    Ok(())
}

fn unwrap_multipart_osz(path: &Path) -> Result<()> {
    let bytes = fs::read(path)?;
    let pk = [0x50u8, 0x4b, 0x03, 0x04];
    let Some(start) = bytes.windows(4).position(|w| w == pk) else {
        return Ok(());
    };
    if start == 0 {
        return Ok(());
    }
    let mut end = bytes.len();
    if let Some(cr) = bytes.iter().position(|&b| b == 0x0d) {
        if cr > 0 {
            let boundary = &bytes[..cr];
            if let Some(tail) = bytes.windows(boundary.len()).rposition(|w| w == boundary) {
                if tail > start + 2 {
                    end = tail - 2;
                }
            }
        }
    }
    fs::write(path, &bytes[start..end])?;
    Ok(())
}

#[derive(Clone)]
struct RetryJob {
    set: Mapset,
    wait_until: Instant,
    mirror: usize,
}

struct TransferResult {
    job: RetryJob,
    result: Result<PathBuf>,
}

async fn download_job(
    client: &reqwest::Client,
    job: RetryJob,
    staging: &Path,
    control: &Control,
    emit: &Emit,
    mirrors: &[String],
    session: Option<&str>,
) -> TransferResult {
    let result: Result<PathBuf> = async {
        control.gate(job.set.id).await?;
        let pending = staging.join(format!("{}.pending", job.set.id));
        if pending.is_file() {
            if let Ok(metadata) = fs::metadata(&pending) {
                emit(Event::Size(job.set.id, metadata.len()));
            }
            emit(Event::Row(job.set.id, RowState::AwaitingVerification));
            return Ok(pending);
        }
        if job.wait_until > Instant::now() {
            control
                .delay(
                    job.set.id,
                    job.wait_until.saturating_duration_since(Instant::now()),
                )
                .await?;
        }
        emit(Event::Row(job.set.id, RowState::Downloading));
        let part = Partial(staging.join(format!("{}.part", job.set.id)));
        let url = if session.is_some() {
            format!("https://osu.ppy.sh/beatmapsets/{}/download", job.set.id)
        } else {
            format!("{}{}", mirrors[job.mirror], job.set.id)
        };
        transfer(
            client,
            &url,
            &part.0,
            job.set.id,
            control,
            emit,
            session,
        )
        .await?;
        control.gate(job.set.id).await?;
        fs::rename(&part.0, &pending)?;
        if let Ok(metadata) = fs::metadata(&pending) {
            emit(Event::Size(job.set.id, metadata.len()));
        }
        emit(Event::Row(job.set.id, RowState::AwaitingVerification));
        Ok(pending)
    }
    .await;
    TransferResult { job, result }
}

pub async fn run(
    sets: Vec<Mapset>,
    destination: Destination,
    control: &Control,
    emit: &Emit,
) -> Result<()> {
    let mirrors = MIRRORS.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    run_with_mirrors(sets, destination, control, emit, &mirrors).await
}

async fn run_with_mirrors(
    sets: Vec<Mapset>,
    destination: Destination,
    control: &Control,
    emit: &Emit,
    mirrors: &[String],
) -> Result<()> {
    use futures_util::{StreamExt, stream::FuturesUnordered};
    use std::collections::VecDeque;
    fs::create_dir_all(&destination.output)
        .with_context(|| format!("Cannot create {}", destination.output.display()))?;
    let staging = destination.output.join(".osu-map-downloader");
    fs::create_dir_all(&staging)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(staging.join("queue.lock"))?;
    lock.try_lock()
        .context("Another downloader is using this folder. Close it and retry.")?;
    let client = history::client()?;
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(staging.join("downloads.jsonl"))?;
    let mut known_404 = std::collections::BTreeSet::<u64>::new();
    if destination.session.is_some() {
        if let Ok(prev) = fs::read_to_string(staging.join("downloads.jsonl")) {
            for line in prev.lines() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                    if v.get("result").and_then(|r| r.as_str()) == Some("failed")
                        && v.get("error").and_then(|e| e.as_str()) == Some("Mirror returned HTTP 404")
                    {
                        if let Some(id) = v.get("mapset_id").and_then(|i| i.as_u64()) {
                            known_404.insert(id);
                        }
                    }
                }
            }
        }
    }
    let sets_backup = sets.clone();
    let mut downloaded = 0usize;
    let mut failures = std::collections::BTreeMap::<u64, String>::new();
    let mut jobs = Vec::new();
    for set in sets {
        if known_404.contains(&set.id) {
            failures.insert(set.id, "Mirror returned HTTP 404".to_owned());
        } else {
            jobs.push(RetryJob { set, wait_until: Instant::now(), mirror: 0 });
        }
    }
    for round in 0..mirrors.len().max(5) {
        if jobs.is_empty() || control.cancelled() {
            break;
        }
        let total = jobs.len();
        let mut done = 0;
        let mut queued = VecDeque::from(std::mem::take(&mut jobs));
        let mut running = FuturesUnordered::new();
        let mut pending = Vec::new();
        let mut retries = Vec::new();
        let phase = if round == 0 {
            "Downloading"
        } else {
            "Retrying failures"
        };
        emit(Event::Status(format!(
            "{phase}: {total} mapsets. Verification starts after this download pass."
        )));
        loop {
            while !queued.is_empty() && running.len() < control.parallel() && !control.cancelled() {
                let job = queued.pop_front().unwrap();
                running.push(download_job(&client, job, &staging, control, emit, mirrors, None));
            }
            if running.is_empty() {
                break;
            }
            let completed = tokio::select! {
                result=running.next()=>result,
                _=control.changed()=>continue,
            };
            let Some(TransferResult { job, result }) = completed else {
                break;
            };
            done += 1;
            match result {
                Ok(path) => {
                    failures.remove(&job.set.id);
                    pending.push((job, path));
                }
                Err(error) => match error.downcast_ref::<Interrupted>() {
                    Some(Interrupted::Cancelled) => {
                        emit(Event::Row(job.set.id, RowState::Ready));
                    }
                    Some(Interrupted::Skipped) => {
                        emit(Event::Row(job.set.id, RowState::Skipped));
                    }
                    None => {
                        let message = error.to_string();
                        failures.insert(job.set.id, message.clone());
                        emit(Event::Row(
                            job.set.id,
                            RowState::Failed(format!("{message} — deferred until the end")),
                        ));
                        let delay = 1;
                        let mirror = (job.mirror + 1) % mirrors.len();
                        retries.push(RetryJob {
                            set: job.set,
                            wait_until: Instant::now() + Duration::from_secs(delay),
                            mirror,
                        });
                    }
                },
            }
            emit(Event::Status(format!(
                "{phase}: {done}/{total} finished · {} active · {} pending · {} deferred",
                running.len(),
                queued.len(),
                retries.len()
            )));
        }
        if control.cancelled() {
            break;
        }
        // No transfer futures remain here. Verify completed files only after all downloads.
        let verify_count = pending.len();
        for (index, (job, path)) in pending.into_iter().enumerate() {
            match control.gate(job.set.id).await {
                Ok(()) => {}
                Err(Interrupted::Cancelled) => break,
                Err(Interrupted::Skipped) => {
                    let _ = fs::remove_file(&path);
                    emit(Event::Row(job.set.id, RowState::Skipped));
                    continue;
                }
            }
            emit(Event::Row(job.set.id, RowState::Verifying));
            emit(Event::Status(format!(
                "Verifying {}/{verify_count}: {} — {}",
                index + 1,
                job.set.artist,
                job.set.title
            )));
            let result = library::verify_download(&path, &job.set, control);
            if control.cancelled() {
                break;
            }
            if control.check(job.set.id) == Err(Interrupted::Skipped) {
                let _ = fs::remove_file(&path);
                emit(Event::Row(job.set.id, RowState::Skipped));
                continue;
            }
            let state = match result {
                Ok(()) => {
                    let mut target = destination.output.join(format!("{}.osz", job.set.id));
                    let mut suffix = 1;
                    while target.exists() {
                        target = destination
                            .output
                            .join(format!("{}-recovered-{suffix}.osz", job.set.id));
                        suffix += 1;
                    }
                    match fs::rename(&path, &target) {
                        Ok(()) => {
                            downloaded += 1;
                            failures.remove(&job.set.id);
                            RowState::Downloaded
                        }
                        Err(error) => {
                            let message = format!("Cannot save {}: {error}", target.display());
                            failures.insert(job.set.id, message.clone());
                            retries.push(job.clone());
                            RowState::Failed(message)
                        }
                    }
                }
                Err(error) => {
                    let _ = fs::remove_file(&path);
                    let message = error.to_string();
                    failures.insert(job.set.id, message.clone());
                    retries.push(RetryJob {
                        set: job.set.clone(),
                        wait_until: Instant::now(),
                        mirror: (job.mirror + 1) % mirrors.len(),
                    });
                    RowState::Failed(format!("Verification failed: {message}"))
                }
            };
            let record = serde_json::json!({"mapset_id":job.set.id,"result":state.label(),"round":round+1,"error":failures.get(&job.set.id),"official_url":format!("https://osu.ppy.sh/beatmapsets/{}",job.set.id)});
            writeln!(log, "{record}")?;
            log.flush()?;
            emit(Event::Row(job.set.id, state));
        }
        jobs = retries;
    }
    if let Some(ref cookie) = destination.session {
        let official_sets: Vec<Mapset> = sets_backup
            .iter()
            .filter(|s| failures.contains_key(&s.id) && control.check(s.id).is_ok())
            .cloned()
            .collect();
        let total_off = official_sets.len();
        for (idx, set) in official_sets.into_iter().enumerate() {
            if control.cancelled() { break; }
            if control.gate(set.id).await.is_err() { continue; }
            emit(Event::Status(format!("Official osu! fallback ({}/{total_off}): {} - {} (paced)", idx + 1, set.artist, set.title)));
            let job = RetryJob { set: set.clone(), wait_until: Instant::now(), mirror: 0 };
            let tr = download_job(&client, job, &staging, control, emit, mirrors, Some(cookie)).await;
            match tr.result {
                Ok(path) => {
                    emit(Event::Row(set.id, RowState::Verifying));
                    if library::verify_download(&path, &set, control).is_ok() {
                        let mut target = destination.output.join(format!("{}.osz", set.id));
                        let mut suffix = 1;
                        while target.exists() {
                            target = destination.output.join(format!("{}-recovered-{suffix}.osz", set.id));
                            suffix += 1;
                        }
                        if fs::rename(&path, &target).is_ok() {
                            downloaded += 1;
                            failures.remove(&set.id);
                            emit(Event::Row(set.id, RowState::Downloaded));
                            let record = serde_json::json!({"mapset_id":set.id,"result":"Downloaded (official)","round":6,"error":null,"official_url":format!("https://osu.ppy.sh/beatmapsets/{}",set.id)});
                            let _ = writeln!(log, "{record}");
                            let _ = log.flush();
                        }
                    } else {
                        let _ = fs::remove_file(&path);
                        failures.insert(set.id, "Official archive failed verification.".to_owned());
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    failures.insert(set.id, msg.clone());
                    if msg.contains("expired or invalid") || msg.contains("HTTP 401") || msg.contains("HTTP 403") {
                        emit(Event::Status("Official osu! fallback stopped: osu_session cookie expired or invalid.".to_owned()));
                        break;
                    }
                }
            }
            if idx + 1 < total_off && !control.cancelled() {
                let _ = control.delay(0, Duration::from_secs(6)).await;
            }
        }
    }
    for (&id, error) in &failures {
        if control.check(id).is_err() {
            continue;
        }
        emit(Event::Row(id, RowState::Failed(error.clone())));
        writeln!(
            log,
            "{}",
            serde_json::json!({"mapset_id":id,"result":"failed","error":error,"official_url":format!("https://osu.ppy.sh/beatmapsets/{id}")})
        )?;
    }
    log.flush()?;
    emit(Event::Finished {
        cancelled: control.cancelled(),
        downloaded,
        failed: failures
            .keys()
            .filter(|id| control.check(**id).is_ok())
            .count(),
    });
    Ok(())
}

pub async fn fetch_sizes(sets: Vec<Mapset>, control: &Control, emit: &Emit) -> Result<()> {
    let mirrors: Vec<String> = MIRRORS.iter().map(|s| s.to_string()).collect();
    fetch_sizes_mirrors(sets, control, emit, &mirrors).await
}

async fn fetch_sizes_mirrors(
    sets: Vec<Mapset>,
    control: &Control,
    emit: &Emit,
    mirrors: &[String],
) -> Result<()> {
    use futures_util::{StreamExt, stream};
    let client = history::client()?;
    let requests = stream::iter(sets)
        .map(|set| {
            let client = &client;
            async move {
                control.check(set.id)?;
                for mirror in mirrors {
                    if let Ok(response) = control
                        .interruptible(set.id, client.head(format!("{mirror}{}", set.id)).send())
                        .await?
                    {
                        if response.status().is_success() {
                            if let Some(size) = response
                                .headers()
                                .get(reqwest::header::CONTENT_LENGTH)
                                .and_then(|value| value.to_str().ok())
                                .and_then(|value| value.parse::<u64>().ok())
                                .filter(|size| *size > 0)
                            {
                                emit(Event::Size(set.id, size));
                                break;
                            }
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
        })
        .buffer_unordered(control.parallel());
    tokio::pin!(requests);
    while requests.next().await.is_some() {
        control.check(0)?;
    }
    Ok(())
}

#[allow(dead_code)]
async fn fetch_sizes_at(
    sets: Vec<Mapset>,
    control: &Control,
    emit: &Emit,
    mirror: &str,
) -> Result<()> {
    use futures_util::{StreamExt, stream};
    let client = history::client()?;
    let requests = stream::iter(sets)
        .map(|set| {
            let client = &client;
            async move {
                control.check(set.id)?;
                let response = control
                    .interruptible(set.id, client.head(format!("{mirror}{}", set.id)).send())
                    .await??;
                if response.status().is_success() {
                    if let Some(size) = response
                        .headers()
                        .get(reqwest::header::CONTENT_LENGTH)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse::<u64>().ok())
                        .filter(|size| *size > 0)
                    {
                        emit(Event::Size(set.id, size));
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
        })
        .buffer_unordered(control.parallel());
    tokio::pin!(requests);
    while requests.next().await.is_some() {
        control.check(0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::Arc,
    };

    fn slow_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 1024000\r\nConnection: close\r\n\r\n",
            );
            for _ in 0..1000 {
                if stream.write_all(&[7; 1024]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        format!("http://{address}/download")
    }

    #[tokio::test]
    async fn head_size_uses_header_without_downloading_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            let n = socket.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).starts_with("HEAD /42 "));
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 9002713\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let received = Arc::new(std::sync::Mutex::new(None));
        let result = received.clone();
        let emit: Emit = Arc::new(move |event| {
            if let Event::Size(id, size) = event {
                *result.lock().unwrap() = Some((id, size));
            }
        });
        fetch_sizes_at(
            vec![Mapset {
                id: 42,
                ..Default::default()
            }],
            &Control::default(),
            &emit,
            &base,
        )
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(*received.lock().unwrap(), Some((42, 9002713)));
    }

    #[tokio::test]
    async fn pause_freezes_file_and_cancel_interrupts_active_stream() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("map.part");
        let c = Arc::new(Control::default());
        let d = c.clone();
        let target = path.clone();
        let url = slow_server();
        let emit: Emit = Arc::new(|_| {});
        let client = history::client().unwrap();
        let task =
            tokio::spawn(async move { transfer(&client, &url, &target, 1, &d, &emit, None).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        c.pause(true);
        tokio::time::sleep(Duration::from_millis(30)).await;
        let before = fs::metadata(&path).unwrap().len();
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(before, fs::metadata(&path).unwrap().len());
        c.cancel();
        let error = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<Interrupted>(),
            Some(&Interrupted::Cancelled)
        );
    }

    #[tokio::test]
    async fn skipping_active_stream_returns_without_finishing_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("map.part");
        let target = path.clone();
        let c = Arc::new(Control::default());
        let d = c.clone();
        let url = slow_server();
        let client = history::client().unwrap();
        let emit: Emit = Arc::new(|_| {});
        let task =
            tokio::spawn(async move { transfer(&client, &url, &target, 1, &d, &emit, None).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        c.skip(1);
        let error = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<Interrupted>(),
            Some(&Interrupted::Skipped)
        );
        assert!(fs::metadata(path).unwrap().len() < 1024000);
        assert!(c.check(2).is_ok());
    }

    #[test]
    fn partial_guard_cleans_only_owned_file() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("test.part");
        fs::write(&p, b"partial").unwrap();
        {
            let _guard = Partial(p.clone());
        }
        assert!(!p.exists());
    }

    #[tokio::test]
    async fn parallel_pipeline_downloads_before_verifying_and_retries_failures_last() {
        use std::{
            io::Cursor,
            sync::{
                Mutex,
                atomic::{AtomicUsize, Ordering},
            },
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_peak = peak.clone();
        std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut socket, _) = listener.accept().unwrap();
                let active = active.clone();
                let peak = server_peak.clone();
                let attempts = attempts.clone();
                std::thread::spawn(move || {
                    let mut req = [0; 2048];
                    let n = socket.read(&mut req).unwrap();
                    let request = String::from_utf8_lossy(&req[..n]);
                    let id: u64 = request
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .trim_start_matches('/')
                        .parse()
                        .unwrap();
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(80));
                    if id == 2 && attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    } else {
                        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
                        zip.start_file("map.osu", zip::write::SimpleFileOptions::default())
                            .unwrap();
                        write!(
                            zip,
                            "osu file format v14\nBeatmapID:{}\nBeatmapSetID:{id}\n",
                            id + 100
                        )
                        .unwrap();
                        let body = zip.finish().unwrap().into_inner();
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .unwrap();
                        socket.write_all(&body).unwrap();
                    }
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        let temp = tempfile::tempdir().unwrap();
        let destination = Destination::new(crate::model::Target::Folder, temp.path().into());
        let events = Arc::new(Mutex::new(Vec::new()));
        let copy = events.clone();
        let emit: Emit = Arc::new(move |e| copy.lock().unwrap().push(e));
        let sets = (1..=3)
            .map(|id| Mapset {
                id,
                beatmap_ids: vec![id + 100],
                ..Default::default()
            })
            .collect();
        run_with_mirrors(sets, destination, &Control::default(), &emit, &[base])
            .await
            .unwrap();
        assert!(peak.load(Ordering::SeqCst) >= 2, "downloads must overlap");
        let events = events.lock().unwrap();
        let mut overall = crate::progress::QueueProgress::start(1..=3);
        for event in events.iter() {
            overall.observe(event);
            if !matches!(event, Event::Finished { .. }) {
                assert!(overall.summary(false, false).position < 1000);
            }
        }
        assert_eq!(overall.summary(false, false).position, 1000);
        assert!(
            overall
                .summary(false, false)
                .label
                .contains("3/3 downloaded and verified")
        );
        let verify = events
            .iter()
            .position(|e| matches!(e, Event::Row(_, RowState::Verifying)))
            .unwrap();
        for id in [1, 3] {
            assert!(events.iter().position(|e|matches!(e,Event::Row(found,RowState::AwaitingVerification)if *found==id)).unwrap()<verify);
        }
        let retried = events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, Event::Row(2, RowState::Downloading)))
            .nth(1)
            .unwrap()
            .0;
        assert!(
            retried > verify,
            "retry must follow first verification pass"
        );
        assert!(events.iter().any(|e| matches!(
            e,
            Event::Finished {
                downloaded: 3,
                failed: 0,
                cancelled: false
            }
        )));
        for id in 1..=3 {
            assert!(temp.path().join(format!("{id}.osz")).is_file());
        }
    }
    #[tokio::test]
    async fn completed_pending_files_resume_without_network_downloads() {
        use std::sync::Mutex;
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join(".osu-map-downloader");
        fs::create_dir(&staging).unwrap();
        let path = staging.join("4.pending");
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        zip.start_file("map.osu", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"osu file format v14\nBeatmapID:104\nBeatmapSetID:4\n")
            .unwrap();
        zip.finish().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let saved = events.clone();
        let emit: Emit = Arc::new(move |e| saved.lock().unwrap().push(e));
        run_with_mirrors(
            vec![Mapset {
                id: 4,
                beatmap_ids: vec![104],
                ..Default::default()
            }],
            Destination::new(crate::model::Target::Folder, temp.path().into()),
            &Control::default(),
            &emit,
            &["http://127.0.0.1:1/".into()],
        )
        .await
        .unwrap();
        assert!(temp.path().join("4.osz").is_file());
        assert!(
            !events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, Event::Row(_, RowState::Downloading)))
        );
    }
}
