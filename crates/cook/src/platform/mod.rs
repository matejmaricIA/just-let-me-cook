//! Platform glue (SPEC.md 7.4). Step 0 covers Windows only; `linux.rs`
//! arrives in step 8.

mod windows;

pub use self::windows::*;
