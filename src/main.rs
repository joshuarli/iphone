mod atc;
mod catalogue;
mod device;
mod engine;
mod plan;
mod source;
mod state;

fn main() {
    match engine::run() {
        Ok(()) => {}
        Err(error) => {
            eprintln!("imusic-sync: {error}");
            std::process::exit(error.code);
        }
    }
}
