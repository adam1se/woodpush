#[path = "src/app.rs"]
mod app;
#[path = "src/engine.rs"]
mod engine;
#[path = "src/game.rs"]
mod game;
#[path = "src/theme.rs"]
mod theme;

fn main() -> eframe::Result<()> {
    app::run()
}
