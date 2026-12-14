pub mod blastem;
pub mod compile_commands;
pub mod doc;
pub mod doctor;
pub mod gdb;
pub mod install;
pub mod make;
pub mod new;
pub mod open;
pub mod rollback;
pub mod uninstall;
pub mod versions;

/// Interactive single-select with the first item preselected; returns the chosen index.
/// Esc prints "Cancelled." and exits.
pub fn pick(prompt: &str, items: &[impl ToString]) -> usize {
    use dialoguer::{Select, theme::ColorfulTheme};
    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt(format!("{prompt} (Esc to cancel)"))
        .items(items.iter().map(ToString::to_string))
        .default(0)
        .interact_opt()
        .unwrap();
    selection.unwrap_or_else(|| {
        println!("Cancelled.");
        std::process::exit(0);
    })
}
