"""Use a native libclang to generate Whisper bindings for the Windows CRT."""
import os
from pathlib import Path

from releases import host


def find_llvm(target, directories):
    """An ARM64 runner can also have x64 developer tools on PATH."""
    machine = {"windows-x86_64": b"\x64\x86", "windows-aarch64": b"\x64\xaa"}[target]
    for directory in directories:
        dll = directory / "libclang.dll"
        if not dll.is_file():
            continue
        with dll.open("rb") as stream:
            if stream.read(2) != b"MZ":
                continue
            stream.seek(0x3c)
            stream.seek(int.from_bytes(stream.read(4), "little"))
            if stream.read(6) == b"PE\0\0" + machine:
                return directory
    raise RuntimeError(f"Install LLVM for {target} and include its bin directory on PATH.")


def main():
    target = host()["target"]
    program_files = Path(os.environ["ProgramFiles"])
    paths = [program_files / "LLVM/bin"]
    paths.extend(Path(p) for p in os.get_exec_path() if Path(p).is_absolute())
    paths.extend(program_files.glob("Microsoft Visual Studio/*/*/VC/Tools/Llvm/*/bin"))
    directory = find_llvm(target, paths)
    print(f"Generating {target} bindings with {directory / 'libclang.dll'}")
    settings = {"LIBCLANG_PATH": directory}
    if target == "windows-aarch64":
        # The pinned ggml CPU backend rejects cl.exe on ARM. Use clang-cl
        # with the Visual Studio ABI and SDK. Ninja avoids the VS generator's
        # default MSVC toolset selection in the Rust cmake build helper.
        compiler = directory / "clang-cl.exe"
        if not compiler.is_file():
            raise RuntimeError("Install the LLVM ARM64 compiler alongside libclang.dll.")
        # The cmake crate supplies its own CMAKE_CXX_FLAGS. Append to those
        # via cc-rs so clang-cl can compile gguf.cpp's exception handlers
        # without losing the selected CRT, UTF-8 or configuration flags.
        # Use a dash so a Git Bash step cannot translate the flag into a path.
        settings.update(CMAKE_GENERATOR="Ninja", CMAKE_C_COMPILER=compiler.as_posix(),
                        CMAKE_CXX_COMPILER=compiler.as_posix(), CXXFLAGS_aarch64_pc_windows_msvc="-EHsc")
    with Path(os.environ["GITHUB_ENV"]).open("a", encoding="utf-8") as env:
        for name, value in settings.items():
            print(f"{name}={value}", file=env)


if __name__ == "__main__":
    main()
