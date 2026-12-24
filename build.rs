fn main() {
    println!("cargo:rerun-if-changed=switcher.ico");
    println!("cargo:rerun-if-changed=switcher.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    embed_resource::compile("switcher.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
