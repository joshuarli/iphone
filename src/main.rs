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
            eprintln!("iphone: {error}");
            std::process::exit(error.code);
        }
    }
}
