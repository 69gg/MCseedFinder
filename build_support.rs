pub fn check_gpu_target(cuda: bool, os: &str, arch: &str, env: &str) {
    match (cuda, os, arch) {
        (_, "linux", "x86_64") => {}
        (true, "windows", "x86_64") if env == "msvc" => {}
        (true, "windows", "x86_64") => {
            panic!("CUDA on Windows requires the x86_64-pc-windows-msvc target, got {env}")
        }
        (true, _, _) => {
            panic!("CUDA supports Linux x86_64 and Windows x86_64 (MSVC), got {os}/{arch}")
        }
        (false, _, _) => panic!("ROCm supports Linux x86_64 only, got {os}/{arch}"),
    }
}

pub fn cudart(os: &str, setting: Option<&str>) -> &'static str {
    match setting {
        Some("static") => "static",
        Some("shared") => "shared",
        None if os == "windows" => "static",
        None => "shared",
        Some(value) => panic!("MCSEED_CUDA_CUDART must be static or shared, got {value:?}"),
    }
}

pub fn cuda_gencode(target: &str) -> String {
    let arch = target.strip_prefix("sm_").unwrap_or(target);
    if let Some(arch) = arch.strip_suffix("+PTX") {
        format!("-gencode=arch=compute_{arch},code=[sm_{arch},compute_{arch}]")
    } else {
        format!("-gencode=arch=compute_{arch},code=sm_{arch}")
    }
}
