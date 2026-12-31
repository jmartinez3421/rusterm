mod app;
mod terminal;
mod theme;

fn main() {
    env_logger::init();
    app::run();
}
