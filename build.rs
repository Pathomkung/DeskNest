fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    let version = env!("CARGO_PKG_VERSION");
    let number = format!("APP_VERSION={},0", version.replace('.', ","));
    let text = format!(r#"APP_TEXT="{version}""#);
    embed_resource::compile("app.rc", &[number, text])
        .manifest_required()
        .expect("Windows resources");
}
