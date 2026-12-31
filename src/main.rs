mod app;
mod autocomplete;
mod config;
mod links;
mod main_view;
mod sidebar;
mod terminal;
mod theme;

fn main() {
    env_logger::init();
    app::run();
}
