"""Check the actual unpacked release image against the locked GPUI resources."""
from pathlib import Path
import sys

from notices import crate_dir


SHADER_NAMES = {
    f"{module}_{stage}.cso"
    for module in (
        "quad", "opaque_quad", "shadow", "path_tile", "underline",
        "monochrome_sprite", "subpixel_sprite", "polychrome_sprite",
    )
    for stage in ("vs", "ps")
}


def shader_output(build_dir):
    candidates = sorted(
        path for path in build_dir.glob("*/out")
        if any(shader.is_file() for shader in path.glob("*.cso"))
    )
    if len(candidates) != 1:
        raise ValueError(
            f"Expected one D3D11 shader output directory under {build_dir}, "
            f"found {len(candidates)}: {', '.join(map(str, candidates)) or 'none'}"
        )
    return candidates[0]


def verify(binary, kit, shaders):
    icons = (kit / "default-icons.txt").read_text(encoding="utf-8").splitlines()
    if not {"icons/play.svg", "icons/square.svg"}.issubset(icons):
        raise ValueError("Missing required toolbar icons")
    for icon in icons:
        svg = (kit / "assets" / icon).read_bytes()
        if b"<svg" not in svg or svg not in binary:
            raise ValueError(f"Missing embedded icon: {icon}")
    objects = {path.name: path for path in shaders.glob("*.cso") if path.is_file()}
    if objects.keys() != SHADER_NAMES:
        raise ValueError(
            f"Unexpected D3D11 shader files: missing {sorted(SHADER_NAMES - objects.keys())}; "
            f"extra {sorted(objects.keys() - SHADER_NAMES)}"
        )
    for path in sorted(objects.values()):
        code = path.read_bytes()
        if not code.startswith(b"DXBC"):
            raise ValueError(f"Invalid D3D11 shader (expected DXBC): {path.name}")
        if code not in binary:
            raise ValueError(f"Missing embedded D3D11 shader: {path.name}")
    print(f"Verified {len(icons)} embedded icons and {len(objects)} D3D11 shaders.")


if __name__ == "__main__":
    # Cargo 1.101 creates an out directory for each unit, including the library.
    shaders = shader_output(Path("target/release/build/gpui_renderer_d3d11"))
    verify(Path(sys.argv[1]).read_bytes(), crate_dir("gpui-kit-assets", "1.1.0"), shaders)
