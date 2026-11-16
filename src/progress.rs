use crate::model::{Event, RowState};
use std::collections::HashMap;

#[derive(Default)]
struct Entry {
    fraction: u64,
    received: bool,
    verified: bool,
    skipped: bool,
}

#[derive(Default)]
pub struct QueueProgress {
    entries: HashMap<u64, Entry>,
    end: Option<End>,
}

enum End {
    Finished { cancelled: bool, failed: usize },
    Error { cancelled: bool },
}

pub struct Summary {
    pub position: usize,
    pub label: String,
    pub error: bool,
    pub stopped: bool,
}

impl QueueProgress {
    pub fn start(ids: impl IntoIterator<Item = u64>) -> Self {
        Self {
            entries: ids.into_iter().map(|id| (id, Entry::default())).collect(),
            end: None,
        }
    }

    pub fn observe(&mut self, event: &Event) {
        if self.entries.is_empty() || self.end.is_some() {
            return;
        }
        match event {
            Event::Progress { id, bytes, total } => {
                if let Some(entry) = self.entries.get_mut(id).filter(|e| !e.skipped) {
                    // Equal weight per mapset; unknown-length responses count on completion.
                    entry.fraction = total
                        .filter(|n| *n > 0)
                        .map(|n| (u128::from(*bytes) * 1000 / u128::from(n)).min(999) as u64)
                        .unwrap_or(0);
                }
            }
            Event::Row(id, state) => {
                if let Some(entry) = self.entries.get_mut(id) {
                    if entry.skipped && *state != RowState::Downloaded {
                        return;
                    }
                    match state {
                        RowState::Downloading | RowState::Failed(_) => *entry = Entry::default(),
                        RowState::AwaitingVerification | RowState::Verifying => {
                            entry.fraction = 1000;
                            entry.received = true;
                        }
                        RowState::Downloaded => {
                            *entry = Entry {
                                fraction: 1000,
                                received: true,
                                verified: true,
                                skipped: false,
                            };
                        }
                        RowState::Skipped => {
                            *entry = Entry {
                                fraction: 1000,
                                skipped: true,
                                ..Entry::default()
                            };
                        }
                        _ => {}
                    }
                }
            }
            Event::Finished {
                cancelled, failed, ..
            } => {
                self.end = Some(End::Finished {
                    cancelled: *cancelled,
                    failed: *failed,
                });
            }
            _ => {}
        }
    }

    pub fn error(&mut self, cancelled: bool) {
        if !self.entries.is_empty() && self.end.is_none() {
            self.end = Some(End::Error { cancelled });
        }
    }

    pub fn summary(&self, paused: bool, cancelling: bool) -> Summary {
        let total = self.entries.len();
        let received = self.entries.values().filter(|e| e.received).count();
        let verified = self.entries.values().filter(|e| e.verified).count();
        let skipped = self.entries.values().filter(|e| e.skipped).count();
        let complete = matches!(
            self.end,
            Some(End::Finished {
                cancelled: false,
                failed: 0
            })
        ) && verified + skipped == total
            && total > 0;
        let position = if complete {
            1000
        } else {
            (self
                .entries
                .values()
                .map(|e| u128::from(e.fraction))
                .sum::<u128>()
                / total.max(1) as u128)
                .min(999) as usize
        };
        let counts = format!(
            "{received}/{total} downloaded · {verified}/{total} verified · {skipped} skipped"
        );
        let (label, error, stopped) = match self.end {
            _ if total == 0 => ("Overall progress: ready to download".into(), false, false),
            Some(End::Finished {
                cancelled: true, ..
            })
            | Some(End::Error { cancelled: true }) => {
                (format!("Cancelled · {counts}"), false, true)
            }
            Some(End::Error { cancelled: false }) => {
                (format!("Stopped by an error · {counts}"), true, false)
            }
            Some(End::Finished { failed, .. }) if failed > 0 => (
                format!(
                    "Finished with errors · {verified}/{total} verified · {failed} failed · {skipped} skipped"
                ),
                true,
                false,
            ),
            _ if complete => (
                format!(
                    "Complete — 100% · {verified}/{total} downloaded and verified · {skipped} skipped"
                ),
                false,
                false,
            ),
            _ => {
                let phase = if cancelling {
                    "Cancelling"
                } else if paused {
                    "Paused"
                } else if received + skipped == total {
                    "Verifying"
                } else {
                    "Downloading / retrying"
                };
                (
                    format!("{phase} — {}% · {counts}", position / 10),
                    false,
                    paused || cancelling,
                )
            }
        };
        Summary {
            position,
            label,
            error,
            stopped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_progress_combines_maps_and_waits_for_verification() {
        let mut queue = QueueProgress::start([1, 2]);
        queue.observe(&Event::Progress {
            id: 1,
            bytes: 50,
            total: Some(100),
        });
        queue.observe(&Event::Progress {
            id: 2,
            bytes: 25,
            total: Some(100),
        });
        assert_eq!(queue.summary(false, false).position, 375);
        for id in [1, 2] {
            queue.observe(&Event::Row(id, RowState::AwaitingVerification));
        }
        assert_eq!(queue.summary(false, false).position, 999);
        assert!(queue.summary(false, false).label.starts_with("Verifying"));
        for id in [1, 2] {
            queue.observe(&Event::Row(id, RowState::Downloaded));
        }
        assert!(queue.summary(false, false).position < 1000);
        queue.observe(&Event::Finished {
            cancelled: false,
            downloaded: 2,
            failed: 0,
        });
        assert_eq!(queue.summary(false, false).position, 1000);
        assert!(queue.summary(false, false).label.starts_with("Complete"));
    }

    #[test]
    fn retry_unknown_size_and_skipping_do_not_inflate_counts() {
        let mut queue = QueueProgress::start([1, 2, 3]);
        queue.observe(&Event::Row(1, RowState::Downloaded));
        queue.observe(&Event::Progress {
            id: 2,
            bytes: 500,
            total: None,
        });
        queue.observe(&Event::Row(2, RowState::AwaitingVerification));
        queue.observe(&Event::Row(2, RowState::Failed("bad archive".into())));
        queue.observe(&Event::Row(2, RowState::Downloading));
        queue.observe(&Event::Row(3, RowState::Skipped));
        queue.observe(&Event::Progress {
            id: 3,
            bytes: 1,
            total: Some(100),
        });
        assert_eq!(queue.summary(false, false).position, 666);
        assert!(queue.summary(true, false).label.starts_with("Paused"));
        queue.observe(&Event::Row(2, RowState::Downloaded));
        queue.observe(&Event::Finished {
            cancelled: false,
            downloaded: 2,
            failed: 0,
        });
        assert_eq!(queue.summary(false, false).position, 1000);
        assert!(queue.summary(false, false).label.contains("1 skipped"));
    }

    #[test]
    fn cancel_and_final_failure_are_never_success() {
        for cancelled in [false, true] {
            let mut queue = QueueProgress::start([1, 2]);
            queue.observe(&Event::Row(1, RowState::Downloaded));
            queue.observe(&Event::Finished {
                cancelled,
                downloaded: 1,
                failed: 1,
            });
            let summary = queue.summary(false, false);
            assert_eq!(summary.position, 500);
            assert!(!summary.label.starts_with("Complete"));
            assert_eq!(summary.error, !cancelled);
            assert_eq!(summary.stopped, cancelled);
        }
        let mut queue = QueueProgress::start([1]);
        queue.error(false);
        assert!(queue.summary(false, false).error);
        assert_eq!(QueueProgress::start([2]).summary(false, false).position, 0);
    }
}
