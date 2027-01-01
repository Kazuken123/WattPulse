use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};

use crate::automation::UpdateInstallationCheck;

const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

struct PendingCheck {
    reply: Receiver<Option<bool>>,
    started: Instant,
    wake_epoch: u64,
    revoked: bool,
}

#[derive(Default)]
pub struct WindowsUpdateProbe(Mutex<Option<PendingCheck>>);

impl WindowsUpdateProbe {
    pub fn poll(&self, wake_epoch: Option<u64>) -> UpdateInstallationCheck {
        use UpdateInstallationCheck::*;
        let (Ok(mut pending), Some(wake_epoch)) = (self.0.lock(), wake_epoch) else {
            return Unavailable;
        };
        if let Some(check) = pending.as_mut() {
            let usable = !check.revoked
                && check.wake_epoch == wake_epoch
                && check.started.elapsed() < CHECK_TIMEOUT;
            match check.reply.try_recv() {
                Ok(busy) if usable => {
                    *pending = None;
                    return match busy {
                        Some(false) => Clear,
                        Some(true) => Busy,
                        None => Unavailable,
                    };
                }
                Ok(_) | Err(TryRecvError::Disconnected) => {
                    *pending = None;
                    return Unavailable;
                }
                Err(TryRecvError::Empty) if usable => return Checking,
                Err(TryRecvError::Empty) => {
                    // A stuck COM call must not spawn additional workers or authorize power.
                    check.revoked = true;
                    return Unavailable;
                }
            }
        }

        let (send, reply) = mpsc::channel();
        let started = Instant::now();
        if thread::Builder::new()
            .name("wattpulse-update-check".into())
            .spawn(move || {
                let _ = send.send(read_installer_busy().ok());
            })
            .is_err()
        {
            return Unavailable;
        }
        *pending = Some(PendingCheck {
            reply,
            started,
            wake_epoch,
            revoked: false,
        });
        Checking
    }

    pub fn revoke(&self) {
        if let Ok(mut pending) = self.0.lock() {
            if let Some(check) = pending.as_mut() {
                check.revoked = true;
                if !matches!(check.reply.try_recv(), Err(TryRecvError::Empty)) {
                    *pending = None;
                }
            }
        }
    }
}

fn read_installer_busy() -> windows::core::Result<bool> {
    // The worker owns its COM apartment. Query the read-only installer status.
    // A pending Windows restart does not indicate an active installation.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = (|| {
            let session: IUpdateSession =
                CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
            let busy = session.CreateUpdateInstaller()?.IsBusy()?;
            Ok(busy.as_bool())
        })();
        CoUninitialize();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdateInstallationCheck::*;

    #[test]
    fn only_fresh_same_wake_replies_are_accepted() {
        for (epoch, age, busy, revoked, expected) in [
            (12, Duration::ZERO, Some(false), false, Clear),
            (12, Duration::ZERO, Some(true), false, Busy),
            (12, Duration::ZERO, None, false, Unavailable),
            (12, CHECK_TIMEOUT, Some(false), false, Unavailable),
            (13, Duration::ZERO, Some(false), false, Unavailable),
            (12, Duration::ZERO, Some(false), true, Unavailable),
        ] {
            let (send, reply) = mpsc::channel();
            let probe = WindowsUpdateProbe(Mutex::new(Some(PendingCheck {
                reply,
                started: Instant::now() - age,
                wake_epoch: 12,
                revoked: false,
            })));
            if revoked {
                probe.revoke();
            }
            send.send(busy).unwrap();
            assert_eq!(probe.poll(Some(epoch)), expected);
        }
    }
}
