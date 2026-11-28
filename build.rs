fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=resources/xa-notes.ico");
        winresource::WindowsResource::new()
            .set_icon("resources/xa-notes.ico")
            .compile()
            .expect("embed XA Notes Windows icon");
    }
}
