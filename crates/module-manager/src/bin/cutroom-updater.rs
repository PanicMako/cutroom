//! A private child of the signed desktop shell. It has no command-line
//! arguments and cannot commit an operation until the shell exits cleanly.
#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    if module_manager::self_update::serve().is_err() {
        std::process::exit(1);
    }
}
