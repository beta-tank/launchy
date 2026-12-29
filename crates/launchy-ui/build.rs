fn main() {
    println!("cargo:rerun-if-changed=assets/launchy.rc");
    println!("cargo:rerun-if-changed=assets/launchy.ico");

    embed_resource::compile_for(
        "assets/launchy.rc",
        ["launchy-desktop"],
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .expect("failed to embed the Windows desktop icon");
}
