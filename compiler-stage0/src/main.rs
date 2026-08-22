use std::env;
use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let status = langc_stage0::driver::run(env::args_os().skip(1), &mut stdout, &mut stderr);
    ExitCode::from(status.code())
}
