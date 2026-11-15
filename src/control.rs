use std::{
    collections::HashSet,
    future::Future,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

pub struct Control {
    cancelled: AtomicBool,
    paused: AtomicBool,
    skipped: Mutex<HashSet<u64>>,
    changed: Notify,
    parallel: AtomicUsize,
    sync_lock: Mutex<()>,
    sync_changed: Condvar,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            skipped: Mutex::new(HashSet::new()),
            changed: Notify::new(),
            parallel: AtomicUsize::new(5),
            sync_lock: Mutex::new(()),
            sync_changed: Condvar::new(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupted {
    Cancelled,
    Skipped,
}
impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Interrupted {}
impl Control {
    pub fn cancel(&self) {
        let _guard = self.sync_lock.lock().unwrap();
        self.cancelled.store(true, Ordering::SeqCst);
        self.sync_changed.notify_all();
        self.changed.notify_waiters();
    }
    pub fn pause(&self, value: bool) {
        let _guard = self.sync_lock.lock().unwrap();
        self.paused.store(value, Ordering::SeqCst);
        self.sync_changed.notify_all();
        self.changed.notify_waiters();
    }
    pub fn skip(&self, id: u64) {
        let _guard = self.sync_lock.lock().unwrap();
        self.skipped.lock().unwrap().insert(id);
        self.sync_changed.notify_all();
        self.changed.notify_waiters();
    }
    pub fn set_parallel(&self, value: usize) {
        self.parallel.store(value.max(1), Ordering::SeqCst);
        self.changed.notify_waiters();
    }
    pub fn parallel(&self) -> usize {
        self.parallel.load(Ordering::SeqCst)
    }
    pub async fn changed(&self) {
        self.changed.notified().await
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    pub fn check(&self, id: u64) -> Result<(), Interrupted> {
        if self.cancelled() {
            Err(Interrupted::Cancelled)
        } else if self.skipped.lock().unwrap().contains(&id) {
            Err(Interrupted::Skipped)
        } else {
            Ok(())
        }
    }
    pub fn checkpoint(&self, id: u64) -> Result<(), Interrupted> {
        let mut guard = self.sync_lock.lock().unwrap();
        loop {
            self.check(id)?;
            if !self.paused.load(Ordering::SeqCst) {
                return Ok(());
            }
            guard = self.sync_changed.wait(guard).unwrap();
        }
    }
    pub async fn gate(&self, id: u64) -> Result<(), Interrupted> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            self.check(id)?;
            if !self.paused.load(Ordering::SeqCst) {
                return Ok(());
            }
            changed.await;
        }
    }
    // Retain the same request/read future across a pause; do not consume extra chunks.
    pub async fn interruptible<F: Future>(
        &self,
        id: u64,
        future: F,
    ) -> Result<F::Output, Interrupted> {
        tokio::pin!(future);
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            self.gate(id).await?;
            tokio::select! {
                biased;
                _ = &mut changed => {},
                result = &mut future => { self.gate(id).await?; return Ok(result); }
            }
        }
    }
    pub async fn delay(&self, id: u64, duration: Duration) -> Result<(), Interrupted> {
        self.interruptible(id, tokio::time::sleep(duration)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[tokio::test]
    async fn pause_holds_pending_work_and_cancel_wakes_it() {
        let control = Arc::new(Control::default());
        control.pause(true);
        let c = control.clone();
        let task = tokio::spawn(async move { c.interruptible(4, async { 42 }).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!task.is_finished());
        control.cancel();
        assert_eq!(task.await.unwrap(), Err(Interrupted::Cancelled));
    }
    #[tokio::test]
    async fn skip_is_scoped_to_one_map_and_wakes_paused_job() {
        let c = Arc::new(Control::default());
        c.pause(true);
        let d = c.clone();
        let job = tokio::spawn(async move { d.gate(12).await });
        c.skip(12);
        assert_eq!(job.await.unwrap(), Err(Interrupted::Skipped));
        c.pause(false);
        assert!(c.gate(13).await.is_ok());
    }
    #[tokio::test]
    async fn resume_releases_work() {
        let c = Arc::new(Control::default());
        c.pause(true);
        let d = c.clone();
        let job = tokio::spawn(async move { d.interruptible(1, async { 7 }).await });
        c.pause(false);
        assert_eq!(job.await.unwrap(), Ok(7));
    }
    #[tokio::test]
    async fn resume_wakes_every_parallel_worker_and_limit_has_no_artificial_cap() {
        let control = Arc::new(Control::default());
        assert_eq!(control.parallel(), 5);
        control.set_parallel(50000);
        assert_eq!(control.parallel(), 50000);
        control.pause(true);
        let mut jobs = vec![];
        for id in 0..10 {
            let c = control.clone();
            jobs.push(tokio::spawn(async move { c.gate(id).await }));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        control.pause(false);
        for job in jobs {
            assert!(
                tokio::time::timeout(Duration::from_secs(1), job)
                    .await
                    .unwrap()
                    .unwrap()
                    .is_ok()
            );
        }
    }
}
