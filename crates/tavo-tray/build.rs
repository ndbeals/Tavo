fn main() {
    // The .rc's own file (the manifest) as well as the .rc.
    println!("cargo:rerun-if-changed=windows");
    // Does nothing when the target isn't Windows.
    embed_resource::compile("windows/app.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
