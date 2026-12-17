fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/gazchess.rc");
        println!("cargo:rerun-if-changed=assets/gazchess.ico");
        embed_resource::compile(
            "assets/gazchess.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("Failed to embed the GazChess icon");
    }
}
