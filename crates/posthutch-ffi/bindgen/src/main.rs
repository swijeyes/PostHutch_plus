//! `uniffi-bindgen` for Posthutch+ (build-time tool, never shipped). Generates
//! the Swift bindings from the compiled `posthutch-ffi` library
//! (`just bindings`).
#![forbid(unsafe_code)]

fn main() {
    uniffi::uniffi_bindgen_main();
}
