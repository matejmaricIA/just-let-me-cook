//! Tells the background process "changed" after a write (SPEC.md 7.1), on a
//! small thread of its own, so the UI never waits on the pipe. Several
//! writes in a row make one message. The main window, and the switcher or
//! the idle popup on its own, each have one.

use std::sync::mpsc;
use std::thread::JoinHandle;

use crate::{
    ipc::Command,
    platform::{self, Endpoint},
};

#[derive(Default)]
pub struct Notifier {
    channel: Option<(mpsc::Sender<()>, JoinHandle<()>)>,
}

impl Notifier {
    pub fn changed(&mut self) {
        if self.channel.is_none() {
            let (sender, receiver) = mpsc::channel::<()>();
            let thread = std::thread::Builder::new()
                .name("notify".into())
                .stack_size(64 * 1024)
                .spawn(move || {
                    while receiver.recv().is_ok() {
                        while receiver.try_recv().is_ok() {}
                        let _ = platform::send(Endpoint::Background, Command::Changed, 1500);
                    }
                });
            match thread {
                Ok(thread) => self.channel = Some((sender, thread)),
                Err(_) => {
                    let _ = platform::send(Endpoint::Background, Command::Changed, 1500);
                    return;
                }
            }
        }
        if let Some((sender, _)) = &self.channel {
            let _ = sender.send(());
        }
    }

    /// Waits for the last message to go out: the process is about to exit,
    /// and a message still queued would be lost with it.
    pub fn finish(&mut self) {
        if let Some((sender, thread)) = self.channel.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}
