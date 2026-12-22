#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    night_shift::run(std::env::args_os())
}
