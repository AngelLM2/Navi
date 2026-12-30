//! What Navi does, without a window: the conversation, the providers, the tools, the settings, the
//! colors. Nothing here knows Slint or Windows, so all of it can be tested anywhere.

pub mod agent;
pub mod blocks;
pub mod chat;
pub mod conversation;
pub mod history;
pub mod internet;
pub mod login;
pub mod mcp;
pub mod memory;
pub mod own;
pub mod prompt;
pub mod provider;
pub mod risk;
pub mod routines;
pub mod secrets;
pub mod settings;
pub mod skills;
mod store;
pub mod theme;
pub mod tools;
