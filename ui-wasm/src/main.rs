//! NoteDeck UI in Leptos (CSR). See PHASE5.md for the migration plan.

// Contracts (state, IPC, viewer API) are written ahead of the stages that use them.
#![allow(dead_code)]

mod app;
#[cfg(debug_assertions)]
mod debug;
mod sidebar;
mod state;
mod tauri;
mod util;
mod viewers;

use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(app::App);
}
