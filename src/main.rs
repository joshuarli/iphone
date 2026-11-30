mod atc;
mod catalogue;
mod cli;
mod coredevice;
mod device;
mod engine;
mod photos;
mod plan;
mod settings;
mod signal;
mod source;
mod state;

fn main() -> std::process::ExitCode {
    cli::run(std::env::args_os())
}
