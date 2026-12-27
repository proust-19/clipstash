mod classify;
mod cli;
mod clipboard;
mod config;
mod gui;
mod sensitive;
mod storage;
mod util;

use anyhow::Result;

fn main() -> Result<()> {
    cli::run()
}
