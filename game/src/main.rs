//! Loyal Defender — binary entry point.
//!
//! cargo-quad-apk packages this `[[bin]]` target (the macroquad attribute
//! macro generates the plain `fn main()` the Android glue calls). All app
//! code lives in the `loyal_defender` lib so it stays testable.

use loyal_defender::{conf, run};

#[macroquad::main(conf)]
async fn main() {
    run().await;
}
