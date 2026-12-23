#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    use tempest_ssh::askpass::{ENV_ANSWER, ENV_SOCK};
    if std::env::var_os(ENV_SOCK).or(std::env::var_os(ENV_ANSWER)).is_some() {
        std::process::exit(tempest_ssh::askpass::run_helper());
    }
    tempest_ssh::run();
}
