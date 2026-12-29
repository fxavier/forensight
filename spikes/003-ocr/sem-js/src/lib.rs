//! No lugar da `wasm-bindgen`, que o `rten` e o `ocrs` pedem sempre em WebAssembly mesmo sem a usar.
//! A verdadeira deixa no módulo importações de JavaScript, e aqui só pode haver as três do anfitrião.

pub mod prelude {
    pub use sem_js_macro::wasm_bindgen;
}
