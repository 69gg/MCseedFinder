#[path = "../build_support.rs"]
mod build_support;

use build_support::{check_gpu_target, cuda_gencode, cudart};

#[test]
fn gpu_targets_and_runtime_defaults() {
    check_gpu_target(true, "windows", "x86_64", "msvc");
    for cuda in [true, false] {
        check_gpu_target(cuda, "linux", "x86_64", "gnu");
    }
    assert_eq!(cudart("windows", None), "static");
    assert_eq!(cudart("linux", None), "shared");
    assert_eq!(cudart("windows", Some("shared")), "shared");
    assert_eq!(cudart("linux", Some("static")), "static");
}

#[test]
#[should_panic(expected = "x86_64-pc-windows-msvc")]
fn windows_cuda_requires_msvc() {
    check_gpu_target(true, "windows", "x86_64", "gnu");
}

#[test]
#[should_panic(expected = "ROCm supports Linux x86_64 only")]
fn windows_rocm_is_unsupported() {
    check_gpu_target(false, "windows", "x86_64", "msvc");
}

#[test]
#[should_panic(expected = "CUDA supports Linux x86_64")]
fn arm_cuda_is_unsupported() {
    check_gpu_target(true, "linux", "aarch64", "gnu");
}

#[test]
#[should_panic(expected = "MCSEED_CUDA_CUDART")]
fn rejects_unknown_runtime() {
    cudart("linux", Some("dynamic"));
}

#[test]
fn cuda_ptx_is_opt_in_per_architecture() {
    for target in ["89", "sm_89"] {
        assert_eq!(cuda_gencode(target), "-gencode=arch=compute_89,code=sm_89");
    }
    for target in ["90+PTX", "sm_90+PTX"] {
        assert_eq!(
            cuda_gencode(target),
            "-gencode=arch=compute_90,code=[sm_90,compute_90]"
        );
    }
}
