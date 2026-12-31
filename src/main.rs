mod app;
mod autocomplete;
mod main_view;
mod sidebar;
mod terminal;
mod theme;

fn main() {
    env_logger::init();
    app::run();
}
