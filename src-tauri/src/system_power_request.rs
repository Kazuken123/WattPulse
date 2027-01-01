use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    CallNtPowerInformation, LastWakeTime, PowerClearRequest, PowerCreateRequest,
    PowerRequestSystemRequired, PowerSetRequest,
};

pub fn last_wake_time() -> Option<u64> {
    let mut count = 0u64;
    let result = unsafe {
        CallNtPowerInformation(
            LastWakeTime,
            None,
            0,
            Some((&mut count as *mut u64).cast()),
            std::mem::size_of::<u64>() as u32,
        )
    };
    result.is_ok().then_some(count)
}
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};

trait RequestApi {
    type Handle;

    fn open(&self) -> Option<Self::Handle>;
    fn set(&self, handle: &Self::Handle) -> bool;
    fn clear(&self, handle: &Self::Handle);
    fn close(&self, handle: Self::Handle);
}

struct WindowsRequest(&'static str);

impl RequestApi for WindowsRequest {
    type Handle = HANDLE;

    fn open(&self) -> Option<HANDLE> {
        let mut reason: Vec<u16> = self.0.encode_utf16().chain(std::iter::once(0)).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(reason.as_mut_ptr()),
            },
        };
        unsafe { PowerCreateRequest(&context).ok() }
    }

    fn set(&self, handle: &HANDLE) -> bool {
        unsafe { PowerSetRequest(*handle, PowerRequestSystemRequired).is_ok() }
    }

    fn clear(&self, handle: &HANDLE) {
        unsafe {
            let _ = PowerClearRequest(*handle, PowerRequestSystemRequired);
        }
    }

    fn close(&self, handle: HANDLE) {
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
}

struct Request<A: RequestApi> {
    api: A,
    handle: Option<A::Handle>,
}

impl<A: RequestApi> Request<A> {
    fn acquire(&mut self) -> bool {
        if self.handle.is_some() {
            return true;
        }
        let Some(handle) = self.api.open() else {
            return false;
        };
        if self.api.set(&handle) {
            self.handle = Some(handle);
            true
        } else {
            self.api.close(handle);
            false
        }
    }

    fn release(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.api.clear(&handle);
            self.api.close(handle);
        }
    }
}

impl<A: RequestApi> Drop for Request<A> {
    fn drop(&mut self) {
        self.release();
    }
}

type Renewal = (Instant, SyncSender<bool>);

fn serve_requests<A: RequestApi>(receiver: Receiver<Renewal>, api: A) {
    let mut request = Request { api, handle: None };
    let mut expires = None::<Instant>;
    loop {
        let renewal = if let Some(deadline) = expires {
            match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(renewal) => renewal,
                Err(RecvTimeoutError::Timeout) => {
                    request.release();
                    expires = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(renewal) = receiver.recv() else { break };
            renewal
        };
        let (deadline, response) = renewal;
        let now = Instant::now();
        if expires.is_some_and(|expires| now >= expires) {
            request.release();
        }
        let accepted = now < deadline && request.acquire();
        expires = accepted.then_some(deadline);
        if !accepted {
            request.release();
        }
        if response.send(accepted).is_err() {
            break;
        }
    }
}

struct Worker {
    renew: SyncSender<Renewal>,
    thread: JoinHandle<()>,
    accepted_until: Option<Instant>,
}

impl Worker {
    fn spawn(reason: &'static str) -> Option<Self> {
        let (renew, receiver) = mpsc::sync_channel::<Renewal>(0);
        let thread = thread::Builder::new()
            .name("wattpulse-system-request".into())
            .spawn(move || serve_requests(receiver, WindowsRequest(reason)))
            .ok()?;
        Some(Self {
            renew,
            thread,
            accepted_until: None,
        })
    }

    fn stop(self) {
        drop(self.renew);
        let _ = self.thread.join();
    }
}

/// The request handle lives on this instance's worker. The worker expires it even
/// if telemetry stalls, and is joined on release before an intentional power action.
#[derive(Default)]
struct Sources {
    worker: Option<Worker>,
    epoch: Option<u64>,
    compute: Option<Instant>,
    orca: Option<Instant>,
}

impl Sources {
    fn sync_epoch(&mut self, epoch: Option<u64>) {
        if epoch.is_none() || self.epoch != epoch {
            if let Some(worker) = self.worker.take() {
                worker.stop();
            }
            *self = Self {
                epoch,
                ..Default::default()
            };
        }
    }
}

#[derive(Default)]
pub struct SystemPowerRequest(Mutex<Sources>);

impl SystemPowerRequest {
    pub fn update(&self, deadline: Option<Instant>) -> bool {
        self.set_source(false, last_wake_time(), deadline)
    }

    pub fn update_orca(&self, epoch: Option<u64>, deadline: Option<Instant>) -> bool {
        self.set_source(true, epoch, deadline)
    }

    fn set_source(
        &self,
        orca: bool,
        observed_epoch: Option<u64>,
        deadline: Option<Instant>,
    ) -> bool {
        let mut sources = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let epoch = last_wake_time();
        sources.sync_epoch(epoch);
        let now = Instant::now();
        let requested =
            deadline.filter(|at| epoch.is_some() && observed_epoch == epoch && *at > now);
        let source = if orca {
            &mut sources.orca
        } else {
            &mut sources.compute
        };
        if source.is_none() && requested.is_none() {
            return false;
        }
        *source = requested;
        if let Some(deadline) = sources.compute.max(sources.orca).filter(|at| *at > now) {
            if sources.worker.is_none() {
                sources.worker = Worker::spawn("WattPulse đang giữ máy thức cho tác vụ đang chạy");
            }
            if let Some(worker) = sources.worker.as_mut() {
                let (response, accepted) = mpsc::sync_channel(0);
                if worker.renew.send((deadline, response)).is_ok() {
                    if let Ok(ok) = accepted.recv() {
                        worker.accepted_until = ok.then_some(deadline);
                        let current_epoch = last_wake_time();
                        if current_epoch != epoch {
                            sources.sync_epoch(current_epoch);
                            return false;
                        }
                        return ok && requested.is_some_and(|at| at > Instant::now());
                    }
                }
            }
        }
        if let Some(worker) = sources.worker.take() {
            worker.stop();
        }
        false
    }

    // A pending request matters even if Windows has not acknowledged it yet.
    #[cfg(feature = "github-updater")]
    pub fn blocks_update(&self) -> bool {
        let Ok(sources) = self.0.try_lock() else { return true };
        sources.compute.max(sources.orca).is_some_and(|until| until > Instant::now())
    }

    pub fn active(&self) -> bool {
        self.source_active(false)
    }

    pub fn orca_active(&self) -> bool {
        self.source_active(true)
    }

    fn source_active(&self, orca: bool) -> bool {
        let Ok(sources) = self.0.lock() else {
            return false;
        };
        let now = Instant::now();
        sources.epoch.is_some()
            && sources.epoch == last_wake_time()
            && (if orca { sources.orca } else { sources.compute }).is_some_and(|at| at > now)
            && sources
                .worker
                .as_ref()
                .and_then(|worker| worker.accepted_until)
                .is_some_and(|at| at > now)
    }
}

impl Drop for SystemPowerRequest {
    fn drop(&mut self) {
        let sources = self.0.get_mut().unwrap_or_else(|error| error.into_inner());
        if let Some(worker) = sources.worker.take() {
            worker.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    struct MockApi {
        events: mpsc::Sender<&'static str>,
        fail_open: Cell<bool>,
        fail_set: Cell<bool>,
    }

    impl RequestApi for MockApi {
        type Handle = ();

        fn open(&self) -> Option<()> {
            self.events.send("open").unwrap();
            (!self.fail_open.replace(false)).then_some(())
        }

        fn set(&self, _: &()) -> bool {
            self.events.send("set").unwrap();
            !self.fail_set.replace(false)
        }

        fn clear(&self, _: &()) {
            // Simulate the API failing to clear. Closing must still happen.
            self.events.send("clear-failed").unwrap();
        }

        fn close(&self, _: ()) {
            self.events.send("close").unwrap();
        }
    }

    #[test]
    fn failed_open_and_set_retry_without_leaking_or_double_setting() {
        let (events, received) = mpsc::channel();
        let api = MockApi {
            events,
            fail_open: Cell::new(true),
            fail_set: Cell::new(true),
        };
        let mut request = Request { api, handle: None };
        assert!(!request.acquire());
        assert!(!request.acquire());
        assert!(request.acquire());
        assert!(request.acquire());
        drop(request);
        assert_eq!(
            received.into_iter().collect::<Vec<_>>(),
            [
                "open",
                "open",
                "set",
                "close",
                "open",
                "set",
                "clear-failed",
                "close"
            ],
        );
    }

    #[test]
    fn watchdog_expires_and_disconnect_clears_an_active_lease() {
        let (events, received) = mpsc::channel();
        let api = MockApi {
            events,
            fail_open: Cell::new(false),
            fail_set: Cell::new(false),
        };
        let (renew, receiver) = mpsc::sync_channel(0);
        let worker = thread::spawn(move || serve_requests(receiver, api));
        let renew_for = |duration| {
            let (response, answer) = mpsc::sync_channel(0);
            renew.send((Instant::now() + duration, response)).unwrap();
            assert!(answer.recv().unwrap());
        };
        renew_for(Duration::from_millis(500));
        for expected in ["open", "set", "clear-failed", "close"] {
            assert_eq!(
                received.recv_timeout(Duration::from_secs(5)).unwrap(),
                expected
            );
        }
        renew_for(Duration::from_secs(5));
        drop(renew);
        worker.join().unwrap();
        assert_eq!(
            received.into_iter().collect::<Vec<_>>(),
            ["open", "set", "clear-failed", "close"]
        );
    }

    #[cfg(feature = "github-updater")]
    #[test]
    fn updater_defers_for_pending_native_requests_even_before_acknowledgement() {
        let request = SystemPowerRequest::default();
        assert!(!request.blocks_update());
        let until = Instant::now() + Duration::from_secs(30);
        let mut sources = request.0.lock().unwrap();
        assert!(request.blocks_update());
        sources.compute = Some(until);
        drop(sources);
        assert!(request.blocks_update());
        let mut sources = request.0.lock().unwrap();
        sources.compute = None;
        sources.orca = Some(until);
        drop(sources);
        assert!(request.blocks_update());
        request.0.lock().unwrap().orca = Some(Instant::now());
        assert!(!request.blocks_update());
    }

    #[test]
    fn overlapping_renewals_clear_once_and_short_suspend_discards_cached_state() {
        let (events, received) = mpsc::channel();
        let api = MockApi {
            events,
            fail_open: Cell::new(false),
            fail_set: Cell::new(false),
        };
        let (renew, receiver) = mpsc::sync_channel(0);
        let thread = thread::spawn(move || serve_requests(receiver, api));
        let deadline = Instant::now() + Duration::from_secs(15);
        for _ in 0..2 {
            // A and B share the handle. B's unchanged deadline survives A's completion.
            let (response, answer) = mpsc::sync_channel(0);
            renew.send((deadline, response)).unwrap();
            assert!(answer.recv().unwrap());
        }
        let mut sources = Sources {
            worker: Some(Worker {
                renew,
                thread,
                accepted_until: Some(deadline),
            }),
            epoch: Some(1),
            compute: None,
            orca: Some(deadline),
        };
        // Simulated manual suspend ends the Win32 request before the lease timer expires.
        sources.sync_epoch(Some(2));
        assert!(sources.worker.is_none());
        assert!(sources.orca.is_none());
        assert_eq!(
            received.into_iter().collect::<Vec<_>>(),
            ["open", "set", "clear-failed", "close"]
        );
    }
}
