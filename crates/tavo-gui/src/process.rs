//! One window per instance. The first launch holds the window's lock and listens on its pipe; a
//! later one asks it to come to the front and exits.

use std::fs::OpenOptions;
use std::io::{self, Read as _, Write as _};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::{AnyWindowHandle, App};
use interprocess::local_socket::Stream;
use interprocess::local_socket::traits::Listener as _;
use tavo_ipc::lock::{self, InstanceLock, LockError};
use tavo_ipc::transport::{bind_gui, connect_gui};
use tavo_ipc::{Instance, Paths};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// What a later launch sends, and what the first answers once it has raised its window.
const SHOW: &[u8; 4] = b"show";
const ACK: &[u8; 2] = b"ok";
/// How long a later launch waits for that answer.
const SHOW_TIMEOUT: Duration = Duration::from_secs(2);

/// The first launch's hold on the instance, for as long as it is kept.
pub struct Listener {
    /// One connection per later launch, waiting for its answer.
    shows: UnboundedReceiver<Stream>,
    _lock: InstanceLock,
}

pub enum Claim {
    /// This is the instance's window.
    First(Listener),
    /// The open window came to the front.
    SentShow,
    /// There is a window (or no way to tell) and it did not answer. Logged.
    GaveUp,
}

/// Takes the instance's window, or asks the one that has it to come to the front.
pub fn claim(instance: &Instance) -> Claim {
    match Paths::for_instance(instance) {
        Ok(paths) => claim_at(&paths, instance),
        Err(e) => {
            eprintln!("tavo-gui: could not create the instance directory: {e}");
            Claim::GaveUp
        }
    }
}

fn claim_at(paths: &Paths, instance: &Instance) -> Claim {
    let error = match lock::acquire_gui(paths) {
        Ok(lock) => match listen(instance) {
            Ok(shows) => return Claim::First(Listener { shows, _lock: lock }),
            Err(e) => format!("could not open the window's pipe: {e}"),
        },
        Err(LockError::AlreadyRunning { pid }) => match send_show(instance) {
            Ok(()) => return Claim::SentShow,
            Err(e) => format!("the open window (pid {pid:?}) did not come to the front: {e}"),
        },
        Err(e) => format!("could not take the window's lock: {e}"),
    };
    log_error(paths, &error);
    Claim::GaveUp
}

/// Reads the window's pipe on its own thread.
fn listen(instance: &Instance) -> io::Result<UnboundedReceiver<Stream>> {
    let listener = bind_gui(instance)?;
    let (shows, received) = unbounded_channel();
    thread::spawn(move || {
        loop {
            let Ok(mut stream) = listener.accept() else {
                // Don't spin on an error that stays.
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            let mut message = [0; SHOW.len()];
            // A later launch exits within SHOW_TIMEOUT, so this read cannot block for good.
            if stream.read_exact(&mut message).is_ok()
                && message == *SHOW
                && shows.send(stream).is_err()
            {
                return;
            }
        }
    });
    Ok(received)
}

/// Asks the open window to come to the front, and waits at most [`SHOW_TIMEOUT`] for it to say so.
fn send_show(instance: &Instance) -> io::Result<()> {
    let (done, outcome) = mpsc::channel();
    let instance = instance.clone();
    // A busy pipe or a hung window blocks without end, so another thread waits; it dies with the
    // process.
    thread::spawn(move || {
        let deadline = Instant::now() + SHOW_TIMEOUT;
        let stream = loop {
            match connect_gui(&instance) {
                // The first window may hold the lock and not listen yet.
                Err(e) if e.kind() == io::ErrorKind::NotFound && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                other => break other,
            }
        };
        let _ = done.send(stream.and_then(|mut stream| {
            stream.write_all(SHOW)?;
            stream.read_exact(&mut [0; ACK.len()])
        }));
    });
    outcome
        .recv_timeout(SHOW_TIMEOUT)
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

/// Brings `window` to the front for each later launch, answering it afterwards.
pub fn raise_on_show(listener: Listener, window: AnyWindowHandle, cx: &mut App) {
    cx.spawn(async move |cx| {
        // The whole listener moves in, so the lock lives as long as this task.
        let mut listener = listener;
        while let Some(mut asker) = listener.shows.recv().await {
            // On Windows this restores and takes the foreground; `cx.activate` does nothing.
            if window
                .update(cx, |_, window, _| window.activate_window())
                .is_err()
            {
                return;
            }
            // Answered only now, so a hung or closing window is reported by the asker.
            let _ = asker.write_all(ACK);
        }
    })
    .detach();
}

/// The window has no console, so the error also goes to `tavo-gui.log` beside the daemon's logs.
// By hand rather than through the subscriber: its files are dated, and the tests read this one.
fn log_error(paths: &Paths, message: &str) {
    eprintln!("tavo-gui: {message}");
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let _ = std::fs::create_dir_all(&paths.log_dir);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.log_dir.join("tavo-gui.log"));
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{seconds} ERROR {message}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, WindowOptions};
    use tempfile::TempDir;

    // Not `super::*`: gpui's glob would shadow `#[test]`.
    use super::{ACK, Claim, claim_at, raise_on_show};
    use tavo_ipc::{Instance, Paths, lock};

    /// An instance no other test or process uses, with its own folder for the lock and the log.
    fn temp_instance() -> (TempDir, Paths, Instance) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let instance = Instance::new(&format!("g-{}-{n}", std::process::id())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_owned());
        (dir, paths, instance)
    }

    fn second_launch(paths: &Paths, instance: &Instance) -> thread::JoinHandle<Claim> {
        let (paths, instance) = (paths.clone(), instance.clone());
        thread::spawn(move || claim_at(&paths, &instance))
    }

    fn log(paths: &Paths) -> String {
        std::fs::read_to_string(paths.log_dir.join("tavo-gui.log")).unwrap_or_default()
    }

    #[test]
    fn first_launch_claims() {
        let (_dir, paths, instance) = temp_instance();
        assert!(matches!(claim_at(&paths, &instance), Claim::First(_)));
    }

    #[test]
    fn second_launch_sends_show() {
        let (_dir, paths, instance) = temp_instance();
        let Claim::First(mut first) = claim_at(&paths, &instance) else {
            panic!("the first launch did not claim");
        };
        let second = second_launch(&paths, &instance);
        let mut asker = first.shows.blocking_recv().expect("no show arrived");
        std::io::Write::write_all(&mut asker, ACK).unwrap();
        assert!(matches!(second.join().unwrap(), Claim::SentShow));
        assert_eq!(log(&paths), "");
    }

    /// The lock is held and nobody listens: a window that is just closing, or not up yet.
    #[test]
    fn second_launch_gives_up() {
        let (_dir, paths, instance) = temp_instance();
        let _held = lock::acquire_gui(&paths).unwrap();
        let started = Instant::now();
        assert!(matches!(claim_at(&paths, &instance), Claim::GaveUp));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(log(&paths).contains("did not come to the front"));
    }

    /// The first window listens but never answers: it is hung.
    #[test]
    fn second_launch_gives_up_on_a_hung_window() {
        let (_dir, paths, instance) = temp_instance();
        let _first = claim_at(&paths, &instance);
        let started = Instant::now();
        assert!(matches!(claim_at(&paths, &instance), Claim::GaveUp));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(log(&paths).contains("did not come to the front"));
    }

    #[test]
    fn instances_do_not_share() {
        let (_a, a_paths, a) = temp_instance();
        let (_b, b_paths, b) = temp_instance();
        let first = claim_at(&a_paths, &a);
        let other = claim_at(&b_paths, &b);
        assert!(matches!(first, Claim::First(_)));
        assert!(matches!(other, Claim::First(_)));
    }

    /// Real pipe, headless windows: nothing on the desktop moves.
    #[gpui_kit::test]
    fn a_show_activates_the_first_window(cx: &mut TestAppContext) {
        let (_dir, paths, instance) = temp_instance();
        let Claim::First(listener) = claim_at(&paths, &instance) else {
            panic!("the first launch did not claim");
        };
        let open = |cx: &mut TestAppContext| {
            let opened = cx.update(|cx| {
                cx.open_window(WindowOptions::default(), |_, cx| {
                    cx.new(|_| gpui_kit::Empty)
                })
            });
            cx.foreground_executor().block_test(opened).unwrap().into()
        };
        let (window, other): (AnyWindowHandle, AnyWindowHandle) = (open(cx), open(cx));
        cx.update_window(other, |_, window, _| window.activate_window())
            .unwrap();
        cx.update(|cx| raise_on_show(listener, window, cx));
        cx.run_until_parked();
        let active = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, _| window.is_window_active())
                .unwrap()
        };
        assert!(!active(cx));

        // The pipe is read on a real thread, so the test has to wait for it.
        cx.executor().allow_parking();
        let second = second_launch(&paths, &instance);
        while !second.is_finished() {
            cx.run_until_parked();
            thread::sleep(Duration::from_millis(5));
        }
        cx.run_until_parked();
        assert!(matches!(second.join().unwrap(), Claim::SentShow));
        assert!(active(cx));
    }
}
