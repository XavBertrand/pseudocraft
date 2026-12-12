#![cfg_attr(all(not(test), not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(feature = "experimental"))]
mod demo;
#[cfg(feature = "experimental")]
mod experimental;

fn main() {
    #[cfg(not(feature = "experimental"))]
    demo::run();
    #[cfg(feature = "experimental")]
    experimental::run();
}
