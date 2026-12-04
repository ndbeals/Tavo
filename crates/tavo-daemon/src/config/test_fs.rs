//! A [`RealFs`] for tests that can fail chosen calls and never sleeps.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::fs::{Fs, RealFs, Replaced};

/// A kind of [`Fs`] call, for choosing which ones fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Read,
    List,
    CreateDir,
    Replace,
    WriteNew,
    Remove,
}

struct Failure {
    op: Op,
    path: PathBuf,
    left: usize,
    error: fn() -> io::Error,
}

/// Something to do just before a call, once.
struct Hook {
    op: Op,
    path: PathBuf,
    run: Option<Box<dyn FnOnce() + Send>>,
}

#[derive(Default)]
struct State {
    failures: Vec<Failure>,
    hooks: Vec<Hook>,
    pauses: Vec<Duration>,
}

/// Wraps [`RealFs`]. Clones share their failures, so a test can keep a handle after giving one
/// away.
#[derive(Clone, Default)]
pub struct TestFs {
    state: Arc<Mutex<State>>,
}

impl TestFs {
    pub fn new() -> TestFs {
        TestFs::default()
    }

    /// Makes the next `times` calls of `op` on exactly `path` fail with a permission error.
    pub fn fail(&self, op: Op, path: &Path, times: usize) {
        self.fail_with(op, path, times, || {
            io::Error::new(io::ErrorKind::PermissionDenied, "injected failure")
        });
    }

    /// Like [`TestFs::fail`], with the error to return (for example a raw OS error).
    pub fn fail_with(&self, op: Op, path: &Path, times: usize, error: fn() -> io::Error) {
        self.state.lock().unwrap().failures.push(Failure {
            op,
            path: path.to_path_buf(),
            left: times,
            error,
        });
    }

    /// Runs `run` once, just before the next `op` on exactly `path` (and before any failure that
    /// was set for it), for a change that happens between two of the store's calls.
    pub fn before(&self, op: Op, path: &Path, run: impl FnOnce() + Send + 'static) {
        self.state.lock().unwrap().hooks.push(Hook {
            op,
            path: path.to_path_buf(),
            run: Some(Box::new(run)),
        });
    }

    /// The waits asked for so far, none of which actually happened.
    pub fn pauses(&self) -> Vec<Duration> {
        self.state.lock().unwrap().pauses.clone()
    }

    fn check(&self, op: Op, path: &Path) -> io::Result<()> {
        // Outside the lock: the hook may use this file system too.
        let hook = {
            let mut state = self.state.lock().unwrap();
            let hit = state
                .hooks
                .iter_mut()
                .find(|h| h.op == op && h.path == path && h.run.is_some());
            hit.and_then(|h| h.run.take())
        };
        if let Some(run) = hook {
            run();
        }
        let mut state = self.state.lock().unwrap();
        let hit = state
            .failures
            .iter_mut()
            .find(|f| f.op == op && f.left > 0 && f.path == path);
        match hit {
            Some(failure) => {
                failure.left -= 1;
                Err((failure.error)())
            }
            None => Ok(()),
        }
    }
}

impl Fs for TestFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.check(Op::Read, path)?;
        RealFs.read(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.check(Op::List, dir)?;
        RealFs.list(dir)
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        self.check(Op::CreateDir, dir)?;
        RealFs.create_dir(dir, private)
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        self.check(Op::Replace, path)?;
        RealFs.replace(path, expected, new, private)
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        self.check(Op::WriteNew, path)?;
        RealFs.write_new(path, bytes, private)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.check(Op::Remove, path)?;
        RealFs.remove(path)
    }

    fn pause(&self, d: Duration) {
        self.state.lock().unwrap().pauses.push(d);
    }
}
