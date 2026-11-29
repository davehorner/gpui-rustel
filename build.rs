fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Large ordinary Studio/DJ documents use the same parser/UI path as the
    // 16 MiB-stack Studio tests. Reserve enough main-thread stack on MSVC.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=gpui-rustel=/STACK:16777216");
    }
}
