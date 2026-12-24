use std::process::ExitCode;

fn main() -> ExitCode {
    match daemon_orb::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("erro: {error:#}");
            ExitCode::FAILURE
        }
    }
}
