//! The window of a browser (docs/design/foundation.md, step B9): the core of Skelpy compiled to WebAssembly, holding
//! what the server sent of a screen, evaluating its expressions as the compiler does, and drawing its view, so the
//! page sends the server what a person does and changes only what differs. The JavaScript of the page (js/runtime.js)
//! is the part a module cannot be: the socket, the address, the elements, and the frames of widgets.

mod events;
pub mod ops;
mod page;
mod paint;
mod window;

#[cfg(target_arch = "wasm32")]
mod abi;

pub use window::Window;
