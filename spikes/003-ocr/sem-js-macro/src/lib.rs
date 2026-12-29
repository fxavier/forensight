use proc_macro::TokenStream;

/// O único uso que sobra é o registo de mensagens do `ocrs`, que fica sem efeito.
#[proc_macro_attribute]
pub fn wasm_bindgen(_: TokenStream, _: TokenStream) -> TokenStream {
    "pub fn js_console_log(_: &str) {}".parse().unwrap()
}
