mod app;
mod branding;
mod cache;
mod canvas;
mod dashboard;
mod frontlight;
mod geometry;
mod model;
mod power;
mod preview;
mod schedule;
mod touch;
mod transitous;

#[cfg(test)]
mod test_support;

fn main() {
    app::run();
}
