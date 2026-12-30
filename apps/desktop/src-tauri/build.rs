fn main() {
    // The window icon is read by generate_context! at compile time. A
    // resource-only replacement must also invalidate an incremental build.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
