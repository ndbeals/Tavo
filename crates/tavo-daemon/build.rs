fn main() {
    // The exe icon, shared with tavo-gui. Does nothing when the target isn't Windows.
    println!("cargo:rerun-if-changed=windows");
    println!("cargo:rerun-if-changed=../../tavo-gui/windows/app-icon.ico");
    embed_resource::compile("windows/app.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
