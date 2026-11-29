//! Opt-in startup trace for the step 0 measurements.
//!
//! With `COOK_TRACE=<file>` set, each process appends
//! `<pid> <event> <ticks> <private working set bytes>` lines, where ticks come
//! from `QueryPerformanceCounter`. That counter is one clock for the whole
//! machine, so a timestamp taken in the background process can be subtracted
//! from one taken in the window process. Without the variable, `mark` costs
//! one counter read and one `OnceLock` check.

use std::{
    fs::File,
    io::Write,
    sync::{Mutex, OnceLock},
};

use crate::platform;

static SINK: OnceLock<Option<Mutex<File>>> = OnceLock::new();

pub fn mark(event: &str) {
    // Read the clock first, so opening the file isn't counted.
    let ticks = platform::qpc_ticks();
    let Some(sink) = SINK.get_or_init(open) else {
        return;
    };
    let memory = platform::private_working_set();
    let line = format!("{} {event} {ticks} {memory}\n", std::process::id());
    if let Ok(mut file) = sink.lock() {
        // One write per line: appends from both processes don't interleave.
        let _ = file.write_all(line.as_bytes());
    }
}

fn open() -> Option<Mutex<File>> {
    let path = std::env::var_os("COOK_TRACE")?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let line = format!(
        "{} qpc_freq {}\n",
        std::process::id(),
        platform::qpc_frequency()
    );
    let _ = file.write_all(line.as_bytes());
    Some(Mutex::new(file))
}
