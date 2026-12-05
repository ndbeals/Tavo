fn main() {
    // Does nothing when the target isn't Windows. No manifest of our own: gpui's is linked.
    embed_resource::compile("windows/app.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
