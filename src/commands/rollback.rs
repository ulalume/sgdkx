use crate::commands::blastem;
use crate::path;
use crate::sgdk;
use crate::staging;
use clap::{Parser, ValueEnum};

#[derive(Parser)]
pub struct Args {
    component: Component,
}

#[derive(Clone, Copy, ValueEnum)]
enum Component {
    Sgdk,
    Blastem,
}

pub fn run(args: &Args) {
    let data = path::config_dir();
    let result = staging::lock(&data).and_then(|lock| match args.component {
        Component::Sgdk => sgdk::rollback(&data, &lock),
        Component::Blastem => blastem::rollback(&data, &lock),
    });
    if let Err(e) = result {
        eprintln!("❌ {e}");
        std::process::exit(1);
    }
}
