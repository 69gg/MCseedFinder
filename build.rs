use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod build_support;

fn collect_c_sources(directory: &Path, sources: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", directory.display()))
        .map(|entry| entry.expect("failed to read directory entry").path())
        .collect();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            let name = path.file_name().and_then(|value| value.to_str());
            if !matches!(name, Some(".github" | "docs" | "loot")) {
                collect_c_sources(&path, sources);
            }
        } else if path.extension().and_then(|value| value.to_str()) == Some("c")
            && path.file_name().and_then(|value| value.to_str()) != Some("tests.c")
        {
            sources.push(path);
        }
    }
}

fn command_path(command: impl AsRef<Path>) -> Option<PathBuf> {
    let candidate = command.as_ref();
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_owned());
    }
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|directory| directory.join(candidate))
            .find(|path| path.is_file())
    })
}

fn rocm_root(hipcc: &Path) -> Option<PathBuf> {
    for variable in ["ROCM_PATH", "HIP_PATH"] {
        if let Some(value) = env::var_os(variable) {
            let path = PathBuf::from(value);
            if path.is_dir() {
                return Some(path);
            }
        }
    }

    if let Some(hipconfig) = command_path("hipconfig")
        && let Ok(output) = Command::new(hipconfig).arg("--path").output()
        && output.status.success()
    {
        let value = String::from_utf8_lossy(&output.stdout);
        let path = PathBuf::from(value.trim());
        if path.is_dir() {
            return Some(path);
        }
    }

    hipcc
        .canonicalize()
        .ok()
        .and_then(|path| path.parent()?.parent().map(Path::to_owned))
        .filter(|path| path.is_dir())
}

// CUDAARCHS=75;80;86;89 and AMDGPU_TARGETS=gfx1030;gfx1031 produce fat binaries.
// Accept the comma/space separated forms used by SDK tools as well.
fn gpu_targets(variable: &str) -> Vec<String> {
    let mut targets = Vec::new();
    for target in env::var(variable)
        .unwrap_or_default()
        .split([';', ','])
        .flat_map(str::split_whitespace)
    {
        if !targets.iter().any(|value| value == target) {
            targets.push(target.to_owned());
        }
    }
    targets
}

fn configure_nvcc() {
    let executable = if cfg!(windows) { "nvcc.exe" } else { "nvcc" };
    if env::var_os("NVCC").is_none()
        && command_path(executable).is_none()
        && let Some(root) = env::var_os("CUDA_PATH")
    {
        let nvcc = Path::new(&root).join("bin").join(executable);
        if nvcc.is_file() {
            // cc reads NVCC from the process, not Build::env.
            // SAFETY: main calls this before starting any threads or invoking cc.
            unsafe { env::set_var("NVCC", nvcc) };
        }
    }
}

fn cuda_library_fallback(build: &cc::Build, target_os: &str, cudart: &str) {
    let windows = target_os == "windows";
    let compiler = build.get_compiler();
    let nvcc = if windows {
        compiler.path().with_extension("exe")
    } else {
        compiler.path().to_owned()
    };
    let Some(nvcc) = command_path(nvcc) else {
        return;
    };
    let root = nvcc.parent().unwrap().join("..");
    // Leave the standard toolkit layout to cc 1.2.66.
    let standard = if windows {
        "lib/x64"
    } else {
        "targets/x86_64-linux/lib"
    };
    if root.join(standard).is_dir() {
        return;
    }
    let library = match (windows, cudart) {
        (true, "static") => "cudart_static.lib",
        (true, _) => "cudart.lib",
        (false, "static") => "libcudart_static.a",
        (false, _) => "libcudart.so",
    };
    let sdk = env::var_os("CUDA_PATH").map(PathBuf::from);
    let directory = if windows { "lib/x64" } else { "lib64" };
    if let Some(path) = std::iter::once(root)
        .chain(sdk)
        .map(|root| root.join(directory))
        .find(|path| path.join(library).is_file())
    {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
}

fn compile_gpu_backend(target_os: &str, cuda: bool, rocm: bool) {
    if cuda {
        let setting = env::var_os("MCSEED_CUDA_CUDART").map(|s| s.to_string_lossy().into_owned());
        let cudart = build_support::cudart(target_os, setting.as_deref());
        let mut build = cc::Build::new();
        build
            .cuda(true)
            .cudart(cudart)
            .file("native/gpu/backend.cu")
            .include("native/gpu")
            .define("MCSEED_GPU_CUDA", None)
            .flag("--std=c++17")
            .warnings(false)
            .flag("-O3")
            .flag("--fmad=false");
        if target_os == "windows" {
            build
                .flag("-allow-unsupported-compiler")
                .flag("-Xcompiler=/utf-8");
        } else {
            build.ccbin(false);
        }
        let targets = gpu_targets("CUDAARCHS");
        if targets.is_empty() {
            // Prefer the visible device on local builds. Set CUDAARCHS when cross-compiling.
            build.flag("--gpu-architecture=native");
        }
        for target in targets {
            build.flag(build_support::cuda_gencode(&target));
        }
        cuda_library_fallback(&build, target_os, cudart);
        build.compile("mcseed_gpu_backend");
        if target_os == "linux" && cudart == "static" {
            for lib in ["dl", "rt", "pthread"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
    }

    if rocm {
        let hipcc_name = env::var("HIPCC").unwrap_or_else(|_| "hipcc".to_owned());
        let hipcc = command_path(&hipcc_name).unwrap_or_else(|| {
            panic!("the rocm feature requires hipcc; install the ROCm HIP SDK or set HIPCC")
        });
        let mut build = cc::Build::new();
        build
            .cpp(true)
            .compiler(&hipcc)
            .file("native/gpu/backend.cu")
            .include("native/gpu")
            .define("MCSEED_GPU_HIP", None)
            .std("c++17")
            .warnings(false)
            .flag("-O3")
            .flag("-ffp-contract=off");
        for target in gpu_targets("AMDGPU_TARGETS") {
            build.flag(format!("--offload-arch={target}"));
        }
        build.compile("mcseed_gpu_backend");

        if let Some(root) = rocm_root(&hipcc) {
            for directory in [root.join("lib"), root.join("lib64")] {
                if directory.is_dir() {
                    println!("cargo:rustc-link-search=native={}", directory.display());
                }
            }
        }
        println!("cargo:rustc-link-lib=dylib=amdhip64");
    }
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap();
    let cuda = env::var_os("CARGO_FEATURE_CUDA").is_some();
    let rocm = env::var_os("CARGO_FEATURE_ROCM").is_some();
    if cuda && rocm {
        panic!("cuda and rocm features cannot be enabled together; pick one GPU backend");
    }
    if cuda || rocm {
        build_support::check_gpu_target(
            cuda,
            &target_os,
            &env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
            &target_env,
        );
    }
    if cuda {
        configure_nvcc();
    }

    let vendor_root = Path::new("vendor/cubiomes");
    let mut sources = Vec::new();
    collect_c_sources(Path::new("native"), &mut sources);
    collect_c_sources(vendor_root, &mut sources);

    let mut build = cc::Build::new();
    build
        .files(&sources)
        .include(vendor_root)
        .std("c11")
        .warnings(false);
    if target_env == "msvc" {
        build.flag("/utf-8").flag("/bigobj");
    } else {
        // Cubiomes legacy biome layers require Java-style wrapping arithmetic.
        build
            .flag_if_supported("-fwrapv")
            .flag_if_supported("-ffp-contract=off")
            .flag_if_supported("-ffunction-sections")
            .flag_if_supported("-fdata-sections");
    }
    build.compile("mcseed_worldgen");

    println!("cargo:rerun-if-changed=build_support.rs");
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=vendor/cubiomes");

    compile_gpu_backend(&target_os, cuda, rocm);

    println!("cargo:rerun-if-env-changed=HIPCC");
    println!("cargo:rerun-if-env-changed=NVCC");
    println!("cargo:rerun-if-env-changed=HIP_PATH");
    println!("cargo:rerun-if-env-changed=ROCM_PATH");
    println!("cargo:rerun-if-env-changed=CUDA_PATH");
    println!("cargo:rerun-if-env-changed=MCSEED_CUDA_CUDART");
    println!("cargo:rerun-if-env-changed=CUDAARCHS");
    println!("cargo:rerun-if-env-changed=AMDGPU_TARGETS");
    if matches!(
        target_os.as_str(),
        "linux" | "freebsd" | "openbsd" | "netbsd"
    ) {
        println!("cargo:rustc-link-lib=m");
    }
}
