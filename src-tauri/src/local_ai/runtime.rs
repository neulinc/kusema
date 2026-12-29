//! Starting and stopping llama-server: the `LocalAiRuntime` platform
//! interface. Windows runs it with no window, inside a Job Object that ends
//! it whenever Kusema exits or crashes. Linux (later) will use
//! `PR_SET_PDEATHSIG`; until then other platforms have no built-in local AI.

use std::path::PathBuf;

/// How to start the server.
#[derive(Clone, Debug)]
pub struct LaunchSpec {
    pub exe: PathBuf,
    pub model: PathBuf,
    pub context: u32,
    pub port: u16,
    /// A new random key for each launch, so other programs on this computer
    /// can't use the server. Passed in the environment, never on the
    /// command line (which other programs can read).
    pub key: String,
    pub log_file: PathBuf,
}

impl LaunchSpec {
    /// llama-server's arguments. Loopback only, no web interface, one slot,
    /// and never repacking (the in-memory copy behind the 2026-12-28 freeze).
    /// Threads are left to llama.cpp, which uses the physical cores.
    pub fn args(&self) -> Vec<String> {
        vec![
            "--model".into(),
            self.model.to_string_lossy().into_owned(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            self.port.to_string(),
            "--ctx-size".into(),
            self.context.to_string(),
            "--no-repack".into(),
            "--no-webui".into(),
            "--parallel".into(),
            "1".into(),
            "--log-file".into(),
            self.log_file.to_string_lossy().into_owned(),
        ]
    }
}

/// A server Kusema started.
pub trait RunningServer: Send {
    /// Still running?
    fn is_alive(&mut self) -> bool;
    /// Ends it (and waits for it).
    fn stop(&mut self);
}

/// The platform interface.
pub trait LocalAiRuntime: Send + Sync {
    /// Whether this platform has a pinned runtime at all.
    fn supported(&self) -> bool;
    fn start(&self, spec: &LaunchSpec) -> Result<Box<dyn RunningServer>, String>;
}

pub fn platform() -> Box<dyn LocalAiRuntime> {
    #[cfg(windows)]
    {
        Box::new(windows::WindowsRuntime)
    }
    #[cfg(not(windows))]
    {
        Box::new(Unsupported)
    }
}

#[cfg(not(windows))]
struct Unsupported;

#[cfg(not(windows))]
impl LocalAiRuntime for Unsupported {
    fn supported(&self) -> bool {
        false
    }
    fn start(&self, _spec: &LaunchSpec) -> Result<Box<dyn RunningServer>, String> {
        Err("The built-in local AI isn't available on this platform yet.".into())
    }
}

#[cfg(windows)]
mod windows {
    use super::{LaunchSpec, LocalAiRuntime, RunningServer};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// The job every server Kusema starts goes into. Its handle is never
    /// closed by Kusema: Windows closes it when Kusema's process ends, for
    /// any reason, and KILL_ON_JOB_CLOSE then ends the server too.
    struct Job(HANDLE);
    // SAFETY: a job handle may be used from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    fn job() -> Option<&'static Job> {
        static JOB: OnceLock<Option<Job>> = OnceLock::new();
        JOB.get_or_init(|| {
            // SAFETY: plain Win32 calls with valid arguments; the handle is
            // kept for the life of the process on purpose.
            unsafe {
                let handle = CreateJobObjectW(None, None).ok()?;
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .ok()?;
                Some(Job(handle))
            }
        })
        .as_ref()
    }

    pub struct WindowsRuntime;

    struct Server(Child);

    impl RunningServer for Server {
        fn is_alive(&mut self) -> bool {
            matches!(self.0.try_wait(), Ok(None))
        }
        fn stop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop();
        }
    }

    impl LocalAiRuntime for WindowsRuntime {
        fn supported(&self) -> bool {
            cfg!(target_arch = "x86_64")
        }

        fn start(&self, spec: &LaunchSpec) -> Result<Box<dyn RunningServer>, String> {
            let job = job().ok_or("Kusema couldn't set up the AI's process safety.")?;
            let mut command = Command::new(&spec.exe);
            command
                .args(spec.args())
                .env("LLAMA_API_KEY", &spec.key)
                // Nothing from Kusema's own environment may change how it
                // runs (a LLAMA_ARG_HOST would open it to the network).
                .env_remove("LLAMA_ARG_HOST")
                .env_remove("LLAMA_ARG_PORT")
                .env_remove("LLAMA_ARG_REPACK")
                .env_remove("LLAMA_ARG_UI")
                .current_dir(spec.exe.parent().unwrap_or(std::path::Path::new(".")))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW);
            let child = command
                .spawn()
                .map_err(|e| format!("Kusema couldn't start the AI: {e}"))?;
            let mut server = Server(child);
            // SAFETY: the child's handle is valid while `server` lives.
            let assigned = unsafe {
                AssignProcessToJobObject(job.0, HANDLE(server.0.as_raw_handle() as *mut _))
            };
            if assigned.is_err() {
                // Without the job it could outlive Kusema: don't keep it.
                server.stop();
                return Err("Kusema couldn't set up the AI's process safety.".into());
            }
            Ok(Box::new(server))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_loopback_only_and_never_repacks() {
        let spec = LaunchSpec {
            exe: PathBuf::from("llama-server.exe"),
            model: PathBuf::from("m.gguf"),
            context: 16_384,
            port: 50_123,
            key: "secret-key".into(),
            log_file: PathBuf::from("ai.log"),
        };
        let args = spec.args();
        let joined = args.join(" ");
        assert!(joined.contains("--host 127.0.0.1"));
        assert!(joined.contains("--port 50123"));
        assert!(joined.contains("--ctx-size 16384"));
        assert!(args.contains(&"--no-repack".to_string()));
        assert!(args.contains(&"--no-webui".to_string()));
        // The key never goes on the command line.
        assert!(!joined.contains("secret-key"));
        assert!(!joined.contains("api-key"));
    }
}
