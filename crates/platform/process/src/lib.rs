//! Vida dos processos filhos por SO. `unsafe` permitido, com `SAFETY` em cada bloco.

use std::{io, process::Child};

/// Faz com que `child` acabe quando este processo acabar, mesmo que seja morto.
///
/// Fora do Windows não faz nada: o filho tem de acabar quando o seu stdin se fechar.
///
/// # Errors
/// Se o sistema recusar. O filho continua a correr: quem chama decide.
#[cfg(not(windows))]
#[allow(clippy::missing_const_for_fn)]
pub fn end_with_this_process(_child: &Child) -> io::Result<()> {
    Ok(())
}

/// Faz com que `child` acabe quando este processo acabar, mesmo que seja morto.
///
/// Fora do Windows não faz nada: o filho tem de acabar quando o seu stdin se fechar.
///
/// # Errors
/// Se o sistema recusar. O filho continua a correr: quem chama decide.
#[cfg(windows)]
pub fn end_with_this_process(child: &Child) -> io::Result<()> {
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
        sync::Mutex,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    // Um só para todos os filhos. Nunca se fecha: é o sistema que o fecha quando o processo acaba,
    // e com ele acabam os filhos.
    static JOB: Mutex<Option<OwnedHandle>> = Mutex::new(None);

    let create = || -> io::Result<OwnedHandle> {
        // SAFETY: os dois ponteiros podem ser nulos: sem nome e com a segurança por omissão, que
        // não deixa os filhos herdarem o handle.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: o handle acabou de ser criado, é válido e mais ninguém o fecha.
        let job = unsafe { OwnedHandle::from_raw_handle(handle) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
        // SAFETY: `limits` é a estrutura que esta classe pede, vive durante a chamada, e `size` é o
        // seu tamanho.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    };

    let mut job = JOB
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let job = match &mut *job {
        Some(job) => job,
        empty => empty.insert(create()?),
    };
    // SAFETY: os dois handles são válidos: o do job é nosso e o do filho é de `child`.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Impede os filhos de herdarem o stdin e o stdout deste processo.
///
/// Fora do Windows não faz nada: um filho recebe os seus no lugar destes.
///
/// # Errors
/// Se o sistema recusar.
#[cfg(not(windows))]
#[allow(clippy::missing_const_for_fn)]
pub fn keep_channels_private() -> io::Result<()> {
    Ok(())
}

/// Impede os filhos de herdarem o stdin e o stdout deste processo.
///
/// Em Windows um filho herda todos os handles herdáveis, e não só os que lhe são dados.
///
/// # Errors
/// Se o sistema recusar.
#[cfg(windows)]
pub fn keep_channels_private() -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

    for handle in [io::stdin().as_raw_handle(), io::stdout().as_raw_handle()] {
        // SAFETY: a chamada só lê o valor do handle; um que não seja válido faz com que falhe.
        if !handle.is_null() && unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use std::{
        env,
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};

    use super::{end_with_this_process, keep_channels_private};

    fn inheritable() -> [bool; 2] {
        use std::os::windows::io::AsRawHandle;
        let handles = [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
        ];
        handles.map(|handle| {
            let mut flags = 0;
            // SAFETY: `flags` vive durante a chamada, que só escreve nele.
            assert_ne!(unsafe { GetHandleInformation(handle, &raw mut flags) }, 0);
            flags & HANDLE_FLAG_INHERIT != 0
        })
    }

    #[test]
    #[ignore = "helper process"]
    fn helper_channels() {
        let before = inheritable();
        keep_channels_private().unwrap();
        println!("\nbefore={before:?} after={:?}", inheritable());
    }

    #[test]
    fn the_channels_are_not_inherited() {
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::helper_channels",
                "--ignored",
                "--nocapture",
            ])
            .stdin(Stdio::piped())
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let expected = "before=[true, true] after=[false, false]";
        assert!(text.contains(expected), "{text}");
    }

    fn is_running(pid: u32) -> bool {
        let filter = format!("PID eq {pid}");
        let mut list = Command::new("tasklist");
        list.args(["/FI", &filter, "/NH", "/FO", "CSV"]);
        let output = list.output().unwrap();
        String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
    }

    /// Um filho que ignora o stdin, e que por isso só acaba com o job.
    #[test]
    #[ignore = "helper process"]
    fn helper_parent() {
        let mut ping = Command::new("ping");
        ping.args(["-n", "120", "127.0.0.1"]);
        let mut child = ping.stdout(Stdio::null()).spawn().unwrap();
        end_with_this_process(&child).unwrap();
        println!("\nchild={}", child.id());
        child.wait().unwrap();
    }

    #[test]
    fn a_child_dies_with_its_killed_parent() {
        let mut parent = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::helper_parent",
                "--ignored",
                "--nocapture",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = BufReader::new(parent.stdout.take().unwrap())
            .lines()
            .find_map(|line| line.unwrap().strip_prefix("child=")?.parse().ok())
            .expect("helper did not report its child");
        assert!(is_running(pid));
        parent.kill().unwrap();
        parent.wait().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while is_running(pid) {
            assert!(Instant::now() < deadline, "orphan");
            thread::sleep(Duration::from_millis(50));
        }
    }
}
