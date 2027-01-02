use super::*;
use std::process::{Child, Command, Stdio};

impl WorkerConfig {
    fn executable(&self) -> Result<PathBuf> {
        if let Some(bin) = &self.binary {
            return Ok(bin.clone());
        }
        let name = match self.kind {
            ChatCompletions | Embeddings => "llama-server",
            ImageGeneration => "sd-server",
            AudioTranscription => "whisper-server",
        };
        let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let sibling_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let system_dirs: &[&str] = if cfg!(target_os = "linux") {
            &["/usr/lib/popcorn"]
        } else if cfg!(target_os = "macos") {
            &["/opt/homebrew/bin"]
        } else {
            &[]
        };
        sibling_dir
            .into_iter()
            .chain(system_dirs.iter().map(PathBuf::from))
            .chain(self.managed_dir.iter().cloned())
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            ))
            .map(|p| p.join(&exe))
            .find(|p| p.is_file())
            .ok_or(Invalid("worker binary unavailable"))
    }
    pub fn command(&self, port: u16) -> Result<Command> {
        let executable = self.executable()?;
        // Built-in servers must always use the fixed privacy and device flags.
        // Only explicitly selected, trusted adapters may supply their own CLI.
        if self.command_args.is_some()
            && (self.binary.is_none()
                || executable
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|name| {
                        ["llama-server", "sd-server", "whisper-server"]
                            .iter()
                            .any(|server| name.eq_ignore_ascii_case(server))
                    }))
        {
            return Err(Invalid("cannot override built-in worker arguments"));
        }
        let mut cmd = Command::new(executable);
        cmd.env_clear();
        for (key, value) in std::env::vars_os() {
            let Some(name) = key.to_str() else { continue };
            if matches!(
                name,
                "PATH"
                    | "HOME"
                    | "TMPDIR"
                    | "CUDA_VISIBLE_DEVICES"
                    | "VK_ICD_FILENAMES"
                    | "SystemRoot"
                    | "WINDIR"
            ) || name.starts_with("METAL_")
                || (cfg!(windows)
                    && ["PATH", "SystemRoot", "WINDIR"]
                        .iter()
                        .any(|v| name.eq_ignore_ascii_case(v)))
            {
                cmd.env(key, value);
            }
        }
        let port = port.to_string();
        if let Some(args) = &self.command_args {
            for arg in args {
                cmd.arg(
                    arg.replace("{port}", &port)
                        .replace("{device}", self.device.as_deref().unwrap_or_default())
                        .replace("{model}", &self.model.to_string_lossy()),
                );
            }
        } else {
            cmd.arg("--model").arg(&self.model);
            if self.kind == ImageGeneration {
                cmd.args(["--listen-ip", "127.0.0.1", "--listen-port", &port]);
            } else {
                cmd.args(["--host", "127.0.0.1", "--port", &port]);
            }
            match self.kind {
                ChatCompletions | Embeddings => {
                    cmd.args([
                        "--ctx-size",
                        &self.context.to_string(),
                        "--parallel",
                        "1",
                        "--no-webui",
                        "--cache-ram",
                        "0",
                        "--fit",
                        "off",
                        "--log-disable",
                    ]);
                    if self.kind == ChatCompletions {
                        cmd.args([
                            "--flash-attn",
                            "on",
                            "--cache-type-k",
                            "q8_0",
                            "--cache-type-v",
                            "q8_0",
                        ]);
                    }
                    if let Some(device) = &self.device {
                        cmd.args([
                            "--device",
                            device,
                            "--n-gpu-layers",
                            if device == "none" { "0" } else { "all" },
                        ]);
                        if device.contains(',') {
                            cmd.args(["--split-mode", "layer"]);
                        }
                    }
                    if self.kind == Embeddings {
                        cmd.arg("--embedding");
                    }
                }
                AudioTranscription => {
                    cmd.args(["--inference-path", AudioTranscription.openai_subpath()]);
                }
                ImageGeneration => {}
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        Ok(cmd)
    }
}

pub(super) struct Process {
    child: Child,
    #[cfg(windows)]
    job: windows::Job,
}
impl Process {
    pub fn spawn(config: &WorkerConfig, port: u16) -> Result<Self> {
        let child = config.command(port)?.spawn()?;
        #[cfg(windows)]
        let job = windows::Job::attach(child)?;
        #[cfg(windows)]
        let (job, child) = job;
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            unsafe extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // The child is its own group leader. Signal descendants even if the
            // leader exited first. Never derive a group from a missing child ID.
            let group = -(self.pid() as i32);
            // SAFETY: kill has no pointer arguments and group is the spawned PGID.
            unsafe {
                kill(group, 15);
            }
            std::thread::sleep(Duration::from_millis(10));
            unsafe {
                kill(group, 9);
            }
        }
        #[cfg(windows)]
        self.job.terminate();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    // Layout of JOBOBJECT_EXTENDED_LIMIT_INFORMATION on Win64.
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
        io_counters: [u64; 6],
        memory: [usize; 4],
    }
    pub struct Job(std::os::windows::io::OwnedHandle);
    impl Job {
        pub fn attach(mut child: Child) -> Result<(Self, Child)> {
            use std::os::windows::io::FromRawHandle;
            // SAFETY: unnamed job, owned once and kept alive for the process lifetime.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                let limits = ExtendedLimits {
                    flags: 0x2000,
                    ..Default::default()
                }; // KILL_ON_JOB_CLOSE
                if h.is_null()
                    || SetInformationJobObject(
                        h,
                        9,
                        std::ptr::from_ref(&limits).cast(),
                        std::mem::size_of::<ExtendedLimits>() as u32,
                    ) == 0
                    || AssignProcessToJobObject(h, child.as_raw_handle()) == 0
                {
                    let err = std::io::Error::last_os_error();
                    if !h.is_null() {
                        CloseHandle(h);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(err.into());
                }
                Ok((
                    Self(std::os::windows::io::OwnedHandle::from_raw_handle(h)),
                    child,
                ))
            }
        }
        pub fn terminate(&self) {
            unsafe {
                TerminateJobObject(self.0.as_raw_handle(), 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llama_splits_layers_only_for_device_lists() {
        for kind in [ChatCompletions, Embeddings] {
            for device in ["CUDA0", "none", "CUDA0,CUDA1", "Vulkan0,Vulkan1"] {
                let mut config = WorkerConfig::new(kind, "model.gguf");
                config.binary = Some("llama-server".into());
                config.device = Some(device.into());
                let command = config.command(8080).unwrap();
                let args: Vec<_> = command
                    .get_args()
                    .map(|arg| arg.to_str().unwrap())
                    .collect();
                assert!(args.windows(2).any(|pair| pair == ["--device", device]));
                if device.contains(',') {
                    assert!(
                        args.windows(2)
                            .any(|pair| pair == ["--split-mode", "layer"])
                    );
                } else {
                    assert!(!args.contains(&"--split-mode"));
                }
            }
        }
    }
}
