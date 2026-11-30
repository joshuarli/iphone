mod atc;
mod catalogue;
mod cli;
mod device;
mod engine;
mod photos;
mod plan;
mod source;
mod state;

fn main() -> std::process::ExitCode {
    cli::run(std::env::args_os())
}
