//! Background thread resetting completed command lists and dropping retired
//! D3D12 COM objects off the submit thread (`VESPER_REAPER`, default on).

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// What goes to the reaper thread: landed flights' host lists ([`recycle_lists`]),
/// or retired objects whose submissions have run ([`bury_objects`]).
pub(crate) enum Reaped<O: Send + 'static> {
    Lists(Vec<(Vec<crate::list::Detached>, Vec<usize>)>),
    Objects(Vec<O>),
}

/// Whether what the host is done with is let go of on a dedicated reaper
/// thread (`VESPER_REAPER=0` disables; live toggleable via [`crate::toggled!`]).
pub(crate) fn enabled() -> bool {
    crate::toggled!("VESPER_REAPER")
}

/// Submits `lists` of landed flights to be reset and returned to the pool
/// on the `vesper-reaper` thread if enabled; otherwise recycles inline.
pub(crate) fn recycle_lists<O: Send + 'static>(
    sender: Option<&'static Sender<Reaped<O>>>,
    landed: Vec<(Vec<crate::list::Detached>, Vec<usize>)>,
) {
    if landed.is_empty() {
        return;
    }
    if let Some(tx) = sender {
        if let Err(std::sync::mpsc::SendError(Reaped::Lists(landed))) = tx.send(Reaped::Lists(landed)) {
            for (lists, order) in landed {
                crate::list::recycle(lists, &order);
            }
        }
    } else {
        for (lists, order) in landed {
            crate::list::recycle(lists, &order);
        }
    }
}

/// Drops `objects` on the `vesper-reaper` thread if enabled; otherwise drops
/// them inline on the caller's thread.
pub(crate) fn bury_objects<O: Send + 'static>(
    sender: Option<&'static Sender<Reaped<O>>>,
    objects: Vec<O>,
) {
    if objects.is_empty() {
        return;
    }
    if let Some(tx) = sender {
        if let Err(std::sync::mpsc::SendError(Reaped::Objects(objects))) = tx.send(Reaped::Objects(objects)) {
            drop(objects);
        }
    } else {
        drop(objects);
    }
}

/// Spawns a persistent background reaper worker thread for object type `O`.
pub(crate) fn spawn_worker<O: Send + 'static>() -> Option<Sender<Reaped<O>>> {
    let (tx, rx) = channel::<Reaped<O>>();
    std::thread::Builder::new()
        .name("vesper-reaper".into())
        .spawn(move || {
            for reaped in rx {
                match reaped {
                    Reaped::Lists(landed) => {
                        let _reaping = crate::timeline::span("reaper: landed lists reset and given back");
                        for (lists, order) in landed {
                            crate::list::recycle(lists, &order);
                        }
                    }
                    Reaped::Objects(objects) => {
                        let _reaping = crate::timeline::span("reaper: retired objects dropped");
                        drop(objects);
                    }
                }
            }
        })
        .ok()
        .map(|_| tx)
}

/// Shared lazy channel used by [`host`](super) when `enabled()` is true.
pub(crate) fn worker<O: Send + 'static>(cell: &'static OnceLock<Option<Sender<Reaped<O>>>>) -> Option<&'static Sender<Reaped<O>>> {
    if !enabled() {
        return None;
    }
    cell.get_or_init(spawn_worker::<O>).as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct DropFlag(Arc<AtomicBool>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    #[test]
    fn background_reaper_drops_retired_objects_asynchronously() {
        static TEST_TX: OnceLock<Option<Sender<Reaped<DropFlag>>>> = OnceLock::new();
        let tx = TEST_TX.get_or_init(spawn_worker::<DropFlag>).as_ref().expect("worker spawns");
        let dropped = Arc::new(AtomicBool::new(false));
        bury_objects(Some(tx), vec![DropFlag(dropped.clone())]);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !dropped.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(dropped.load(Ordering::Acquire), "reaper worker must drop retired object");
    }

    #[test]
    fn inline_fallback_drops_immediately_when_sender_is_none() {
        let dropped = Arc::new(AtomicBool::new(false));
        bury_objects::<DropFlag>(None, vec![DropFlag(dropped.clone())]);
        assert!(dropped.load(Ordering::Acquire));
    }
}
