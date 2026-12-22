use std::process::ExitCode;

use night_shift::{parse_args, version_line, Action, BIN_NAME, USAGE};

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)) {
        Ok(Action::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("{}", version_line());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("Try '{BIN_NAME} --help' for usage.");
            ExitCode::from(2)
        }
    }
}
