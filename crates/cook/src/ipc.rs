//! The message format on the local IPC channel (SPEC.md 7.1).
//!
//! A client connects, writes one command word, reads a one-byte reply and
//! hangs up. The transport (named pipe, Unix socket) lives in `platform`.
//! Commands carry no data: anything more goes through the database, which is
//! the single source of truth.
//!
//! In the window process a pipe thread takes the commands and hands them to
//! the UI thread ([`Relay`]), which may be busy for a moment: a slow disk, a
//! GPU driver, a long frame. Then the pipe thread answers [`Reply::Busy`]
//! (the command waits its turn) instead of making the background process
//! think the window is going away; only a UI thread that hasn't taken a
//! command for [`HUNG_AFTER`] is reported as [`Reply::Hung`].
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Show the main window.
    Main,
    /// Open the quick switcher.
    Switcher,
    /// Stop the running timer, or resume the last entry (`cook toggle`).
    /// Only the background process handles it.
    Toggle,
    /// Show the idle popup: an answerable question waits in the database
    /// (`crate::idle`). Sent by the background process to the window process.
    Idle,
    /// The sender wrote to the database: re-read what's on screen. Either
    /// process sends it after each write.
    Changed,
    /// Quit (sent to the window process when the app quits).
    Quit,
}

impl Command {
    pub fn as_str(self) -> &'static str {
        match self {
            Command::Main => "main",
            Command::Switcher => "switcher",
            Command::Toggle => "toggle",
            Command::Idle => "idle",
            Command::Changed => "changed",
            Command::Quit => "quit",
        }
    }

    /// Whether it asks for a window: a window process that can't show it
    /// hands it back to the background process (see [`Answer`]).
    pub fn needs_window(self) -> bool {
        matches!(self, Command::Main | Command::Switcher | Command::Idle)
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        match std::str::from_utf8(bytes).ok()?.trim() {
            "main" => Some(Command::Main),
            "switcher" => Some(Command::Switcher),
            "toggle" => Some(Command::Toggle),
            "idle" => Some(Command::Idle),
            "changed" => Some(Command::Changed),
            "quit" => Some(Command::Quit),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The receiver took care of the command.
    Done,
    /// The window process is closing, or can't turn into the requested
    /// window: the background process should wait for it to exit and start
    /// a new one.
    Respawn,
    /// The window process's UI thread is busy: the command waits its turn
    /// and will be carried out, or handed back if the window can't.
    Busy,
    /// The window process's UI thread has taken no command for
    /// [`HUNG_AFTER`]: it has stopped, and the process can go.
    Hung,
}

impl Reply {
    pub fn byte(self) -> u8 {
        match self {
            Reply::Done => b'k',
            Reply::Respawn => b'r',
            Reply::Busy => b'b',
            Reply::Hung => b'h',
        }
    }

    pub fn from_byte(byte: u8) -> Self {
        match byte {
            b'k' => Reply::Done,
            b'b' => Reply::Busy,
            b'h' => Reply::Hung,
            _ => Reply::Respawn,
        }
    }
}

/// How long the pipe thread waits for the UI thread's answer before it
/// answers [`Reply::Busy`].
pub const ANSWER_WAIT: Duration = Duration::from_millis(1000);

/// How long a command may wait untaken before the UI thread counts as
/// stopped. A stall of a few seconds (a disk, a GPU driver) is normal on a
/// busy PC; this isn't.
pub const HUNG_AFTER: Duration = Duration::from_secs(10);

/// A command handed from the window process's pipe thread to its UI thread.
pub struct Request {
    pub command: Command,
    pub answer: Answer,
}

/// The UI thread's answer to one [`Request`], and whether the pipe thread
/// still waits for it. Both sides decide under one lock, so an answer is
/// either relayed or known to be late, never lost in between.
#[derive(Clone, Default)]
pub struct Answer(Arc<(Mutex<Slot>, Condvar)>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Slot {
    #[default]
    Waiting,
    Given(Reply),
    /// The pipe thread stopped waiting and answered `Busy`.
    Late,
    /// … and the UI thread has since taken the command.
    LateTaken,
}

impl Answer {
    /// The UI thread's answer. `false` if it's late: the pipe thread has
    /// told the background process `Busy`, so a window process that can't
    /// do the command must hand it back (`Command::needs_window`).
    pub fn give(&self, reply: Reply) -> bool {
        let (slot, ready) = &*self.0;
        let Ok(mut slot) = slot.lock() else {
            return false;
        };
        if matches!(*slot, Slot::Late | Slot::LateTaken) {
            *slot = Slot::LateTaken;
            return false;
        }
        *slot = Slot::Given(reply);
        ready.notify_one();
        true
    }

    /// The pipe thread: the answer, if it comes within `timeout`; after
    /// that the answer counts as late.
    fn wait(&self, timeout: Duration) -> Option<Reply> {
        let (slot, ready) = &*self.0;
        let slot = slot.lock().ok()?;
        let (mut slot, _) = ready
            .wait_timeout_while(slot, timeout, |s| *s == Slot::Waiting)
            .ok()?;
        match *slot {
            Slot::Given(reply) => Some(reply),
            _ => {
                *slot = Slot::Late;
                None
            }
        }
    }

    /// Whether the UI thread has taken the command, in time or late.
    fn taken(&self) -> bool {
        self.0
            .0
            .lock()
            .is_ok_and(|s| matches!(*s, Slot::Given(_) | Slot::LateTaken))
    }
}

/// Whether the window process is closing: set by its UI thread, read by its
/// pipe thread, which then answers `Respawn` itself. One lock covers the
/// check and the queueing, so a command can't slip in after the UI thread's
/// last look at its inbox ([`Closing::close_then`]).
#[derive(Clone, Default)]
pub struct Closing(Arc<Mutex<bool>>);

impl Closing {
    pub fn get(&self) -> bool {
        self.0.lock().is_ok_and(|c| *c)
    }

    pub fn set(&self, closing: bool) {
        if let Ok(mut c) = self.0.lock() {
            *c = closing;
        }
    }

    /// Marks it closing and runs `last` (the UI thread's last look at its
    /// inbox) before any command can be queued again.
    pub fn close_then(&self, last: impl FnOnce()) {
        let guard = self.0.lock();
        if let Ok(mut c) = guard {
            *c = true;
            last();
        }
    }

    /// Runs `queue` unless closing; `false` if it didn't, or it failed.
    fn unless_closing(&self, queue: impl FnOnce() -> bool) -> bool {
        self.0.lock().is_ok_and(|c| !*c && queue())
    }
}

/// The window process's pipe thread: hands each command to the UI thread
/// and answers for it (see the module notes).
pub struct Relay {
    inbox: mpsc::Sender<Request>,
    closing: Closing,
    wait: Duration,
    hung_after: Duration,
    /// The oldest command still untaken after the pipe thread answered
    /// `Busy` for it, and when it did.
    late: Option<(Answer, Instant)>,
}

impl Relay {
    pub fn new(inbox: mpsc::Sender<Request>, closing: Closing) -> Self {
        Self::with_times(inbox, closing, ANSWER_WAIT, HUNG_AFTER)
    }

    fn with_times(
        inbox: mpsc::Sender<Request>,
        closing: Closing,
        wait: Duration,
        hung_after: Duration,
    ) -> Self {
        Relay {
            inbox,
            closing,
            wait,
            hung_after,
            late: None,
        }
    }

    /// Hands `command` to the UI thread (`wake` makes it look) and returns
    /// the answer for the pipe.
    pub fn relay(&mut self, command: Command, wake: impl FnOnce()) -> Reply {
        if let Some((answer, since)) = &self.late {
            if answer.taken() {
                self.late = None;
            } else if since.elapsed() >= self.hung_after {
                return Reply::Hung;
            }
        }
        let answer = Answer::default();
        let queued = self.closing.unless_closing(|| {
            self.inbox
                .send(Request {
                    command,
                    answer: answer.clone(),
                })
                .is_ok()
        });
        if !queued {
            return Reply::Respawn;
        }
        wake();
        match answer.wait(self.wait) {
            Some(reply) => reply,
            None => {
                if self.late.is_none() {
                    self.late = Some((answer, Instant::now()));
                }
                Reply::Busy
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_round_trips() {
        use Command::*;
        for c in [Main, Switcher, Toggle, Idle, Changed, Quit] {
            assert_eq!(Command::parse(c.as_str().as_bytes()), Some(c));
        }
        assert_eq!(Command::parse(b" changed\r\n"), Some(Changed));
        assert_eq!(Command::parse(b"nope"), None);
        assert_eq!(Command::parse(&[0xff, 0xfe]), None);
        for r in [Reply::Done, Reply::Respawn, Reply::Busy, Reply::Hung] {
            assert_eq!(Reply::from_byte(r.byte()), r);
        }
        assert!(Main.needs_window() && Idle.needs_window() && !Changed.needs_window());
    }

    /// A relay with short times, and the UI thread's end of its inbox.
    fn relay() -> (Relay, mpsc::Receiver<Request>, Closing) {
        let (send, inbox) = mpsc::channel();
        let closing = Closing::default();
        let relay = Relay::with_times(
            send,
            closing.clone(),
            Duration::from_millis(100),
            Duration::from_millis(400),
        );
        (relay, inbox, closing)
    }

    #[test]
    fn an_answer_in_time_is_relayed() {
        let (mut relay, inbox, _) = relay();
        let ui = std::thread::spawn(move || {
            let request = inbox.recv().unwrap();
            assert_eq!(request.command, Command::Switcher);
            assert!(request.answer.give(Reply::Done));
        });
        assert_eq!(relay.relay(Command::Switcher, || {}), Reply::Done);
        ui.join().unwrap();
    }

    #[test]
    fn a_busy_ui_thread_gets_busy_not_respawn_and_its_late_answer_is_known() {
        let (mut relay, inbox, _) = relay();
        // The UI thread is stuck in a long frame: the command waits.
        assert_eq!(relay.relay(Command::Main, || {}), Reply::Busy);
        let request = inbox.try_recv().unwrap();
        // It gets to it later: too late to be relayed, which it learns, so it
        // can hand a "can't" back to the background process.
        assert!(!request.answer.give(Reply::Respawn));
        // Taken now, so the UI thread isn't counted as stopped.
        std::thread::sleep(Duration::from_millis(450));
        let ui = std::thread::spawn(move || {
            assert!(inbox.recv().unwrap().answer.give(Reply::Done));
        });
        assert_eq!(relay.relay(Command::Changed, || {}), Reply::Done);
        ui.join().unwrap();
    }

    #[test]
    fn a_ui_thread_that_takes_nothing_for_a_while_is_hung() {
        let (mut relay, inbox, _) = relay();
        assert_eq!(relay.relay(Command::Switcher, || {}), Reply::Busy);
        // Pressed again soon after: still just busy.
        assert_eq!(relay.relay(Command::Switcher, || {}), Reply::Busy);
        std::thread::sleep(Duration::from_millis(450));
        // The first one has waited longer than allowed, untaken.
        assert_eq!(relay.relay(Command::Switcher, || {}), Reply::Hung);
        // A hung UI thread gets no more commands queued.
        assert_eq!(inbox.try_iter().count(), 2);
    }

    #[test]
    fn a_closing_window_answers_respawn_without_queueing() {
        let (mut relay, inbox, closing) = relay();
        closing.set(true);
        assert_eq!(
            relay.relay(Command::Main, || panic!("no wake")),
            Reply::Respawn
        );
        assert!(inbox.try_recv().is_err());
        // Its last look at the inbox happens under the same lock.
        closing.set(false);
        assert_eq!(relay.relay(Command::Idle, || {}), Reply::Busy);
        let mut left = Vec::new();
        closing.close_then(|| left.extend(inbox.try_iter().map(|r| r.command)));
        assert_eq!(left, [Command::Idle]);
        assert!(closing.get());
    }
}
