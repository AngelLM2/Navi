//! What Navi does, without a window. Nothing here knows Slint or Windows, so all of it can be tested
//! anywhere.
//!
//! - [`ai`]: who answers, what they are told, and the loop of asking, using tools and going on.
//! - [`tools`]: what an answer can do, where it comes from (Navi, MCP servers, the internet) and what is
//!   too serious to do without asking.
//! - [`code`]: working in a folder of the person's: the projects, what changed in them, and putting it back.
//! - [`data`]: what stays on this computer: settings, secrets, memory, routines, conversations.
//! - [`update`]: is there a newer Navi, and bringing it.
//! - [`theme`]: the colors.

pub mod ai;
pub mod code;
pub mod data;
pub mod theme;
pub mod tools;
pub mod update;
