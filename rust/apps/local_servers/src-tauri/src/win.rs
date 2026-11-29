//! The Win32 calls the app needs, kept in one place: TCP tables, process handles, starting a
//! server without a window, an exclusive test bind, and opening things with the shell.

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, AsRawSocket, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_SAME_ACCESS, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, FILETIME, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{setsockopt, AF_INET, AF_INET6, SOCKET, SOL_SOCKET, SO_EXCLUSIVEADDRUSE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess, GetProcessTimes,
    InitializeProcThreadAttributeList, OpenProcess, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_ACCESS_RIGHTS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn io_error(error: windows::core::Error) -> io::Error {
    // HRESULT_FROM_WIN32 keeps the Win32 code in the low word, which gives the system message.
    let code = error.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(error.message())
    }
}

// ------------------------------------------------------------------------- processes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// No process has this id (any more).
    NotFound,
    Denied,
}

/// An open process handle. While it is held, Windows does not give the pid to another process.
#[derive(Debug)]
pub struct Process {
    handle: OwnedHandle,
}

impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Self, OpenError> {
        // SAFETY: OpenProcess returns a new handle that OwnedHandle closes.
        match unsafe { OpenProcess(access, false, pid) } {
            Ok(handle) => Ok(Self { handle: unsafe { OwnedHandle::from_raw_handle(handle.0) } }),
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Err(OpenError::NotFound),
            Err(_) => Err(OpenError::Denied),
        }
    }

    /// Enough to read the creation time.
    pub fn query(pid: u32) -> Result<Self, OpenError> {
        Self::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    }

    /// Enough to also wait for it.
    pub fn watch(pid: u32) -> Result<Self, OpenError> {
        Self::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
    }

    pub fn for_stop(pid: u32) -> Result<Self, OpenError> {
        Self::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE)
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// Creation time in 100 ns units since 1601 (FILETIME). With the pid, it identifies a process.
    pub fn created(&self) -> Option<u64> {
        let (mut created, mut exited, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetProcessTimes(self.raw(), &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    pub fn is_running(&self) -> bool {
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_TIMEOUT }
    }

    /// True once the process has exited.
    pub fn wait(&self, timeout: Duration) -> bool {
        let millis = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        unsafe { WaitForSingleObject(self.raw(), millis) == WAIT_OBJECT_0 }
    }

    /// The exit code, once it has exited.
    pub fn exit_code(&self) -> Option<i32> {
        if self.is_running() {
            return None;
        }
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(self.raw(), &mut code) }.ok()?;
        Some(code as i32)
    }

    pub fn terminate(&self) -> bool {
        unsafe { TerminateProcess(self.raw(), 1) }.is_ok()
    }
}

pub fn process_created(pid: u32) -> Option<u64> {
    Process::query(pid).ok()?.created()
}

// ------------------------------------------------------------------------- starting

fn inheritable(handle: HANDLE) -> io::Result<OwnedHandle> {
    let mut copy = HANDLE::default();
    unsafe {
        let me = GetCurrentProcess();
        DuplicateHandle(me, handle, me, &mut copy, 0, true, DUPLICATE_SAME_ACCESS).map_err(io_error)?;
        Ok(OwnedHandle::from_raw_handle(copy.0))
    }
}

/// `KEY=VALUE\0…\0\0`, sorted the way Windows keeps environment blocks.
fn environment_block(vars: &[(OsString, OsString)]) -> Vec<u16> {
    let mut sorted: Vec<&(OsString, OsString)> = vars.iter().collect();
    sorted.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (key, value) in sorted {
        block.extend(key.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

pub struct Started {
    pub pid: u32,
    pub process: Process,
}

/// Start `command_line` as Windows reads it (the user's quoting is kept), without a console
/// window, in its own process group, with stdout and stderr going to `output`.
///
/// Only those handles are inherited: a server we start must not keep the hub's log pipes (or any
/// other handle this app inherited) open after the app closes.
pub fn spawn_hidden(command_line: &str, cwd: Option<&Path>, env: &[(OsString, OsString)], output: &File) -> io::Result<Started> {
    let nul = std::fs::OpenOptions::new().read(true).open("NUL")?;
    let stdin = inheritable(HANDLE(nul.as_raw_handle()))?;
    let out = inheritable(HANDLE(output.as_raw_handle()))?;
    let handles = [HANDLE(stdin.as_raw_handle()), HANDLE(out.as_raw_handle())];

    let mut size = 0usize;
    // The first call only reports the size, so its error is expected.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size) }.map_err(io_error)?;

    let result = (|| {
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast::<c_void>()),
                std::mem::size_of_val(&handles),
                None,
                None,
            )
        }
        .map_err(io_error)?;

        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = handles[1];
        startup.lpAttributeList = list;

        let mut line = wide(command_line);
        let block = environment_block(env);
        let folder = cwd.map(|c| wide(c.as_os_str()));
        let folder_ptr = folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
        let mut info = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
                Some(block.as_ptr().cast::<c_void>()),
                folder_ptr,
                std::ptr::from_ref(&startup).cast(),
                &mut info,
            )
        }
        .map_err(io_error)?;
        // SAFETY: both handles are new and owned by us from here.
        drop(unsafe { OwnedHandle::from_raw_handle(info.hThread.0) });
        let process = Process { handle: unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) } };
        Ok(Started { pid: info.dwProcessId, process })
    })();

    unsafe { DeleteProcThreadAttributeList(list) };
    result
}

// ------------------------------------------------------------------------- TCP tables

/// The raw table for one address family, retried while it grows between the size and data calls.
fn tcp_table(family: u32) -> io::Result<Vec<u32>> {
    let mut size = 0u32;
    let mut buffer: Vec<u32> = Vec::new();
    for _ in 0..8 {
        let pointer = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast::<c_void>());
        let code = unsafe { GetExtendedTcpTable(pointer, &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        if code == 0 && !buffer.is_empty() {
            return Ok(buffer);
        }
        if code != 0 && code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        // A little headroom for sockets opened meanwhile.
        buffer = vec![0; (size as usize + 4096).div_ceil(4)];
        size = (buffer.len() * 4) as u32;
    }
    Err(io::Error::other("the TCP table kept changing"))
}

/// Rows of an `{ dwNumEntries, table[] }` structure.
fn rows<Row: Copy>(buffer: &[u32], offset: usize) -> Vec<Row> {
    let count = buffer.first().copied().unwrap_or(0) as usize;
    let bytes = buffer.len() * 4;
    let fits = bytes.saturating_sub(offset) / std::mem::size_of::<Row>();
    let base = buffer.as_ptr().cast::<u8>();
    // SAFETY: only rows that lie inside the buffer are read, without assuming alignment.
    (0..count.min(fits))
        .map(|i| unsafe { std::ptr::read_unaligned(base.add(offset + i * std::mem::size_of::<Row>()).cast::<Row>()) })
        .collect()
}

/// The port is in network byte order in the low 16 bits.
fn port_of(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

/// Every listening TCP socket as (address, port, owning pid), IPv4 and IPv6.
pub fn tcp_listeners() -> io::Result<Vec<(IpAddr, u16, u32)>> {
    let mut found = Vec::new();
    let v4 = tcp_table(u32::from(AF_INET.0))?;
    for row in rows::<MIB_TCPROW_OWNER_PID>(&v4, std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table)) {
        let address = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
        found.push((IpAddr::V4(address), port_of(row.dwLocalPort), row.dwOwningPid));
    }
    let v6 = tcp_table(u32::from(AF_INET6.0))?;
    for row in rows::<MIB_TCP6ROW_OWNER_PID>(&v6, std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table)) {
        let address = Ipv6Addr::from(row.ucLocalAddr);
        found.push((IpAddr::V6(address), port_of(row.dwLocalPort), row.dwOwningPid));
    }
    Ok(found)
}

// ------------------------------------------------------------------------- ports

/// Bind the way a server would, with exclusive use, so a shared bind by someone else does not
/// make the port look free.
pub fn can_bind_exclusive(address: Ipv4Addr, port: u16) -> bool {
    let Ok(socket) = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None) else {
        return false;
    };
    let on = 1i32.to_ne_bytes();
    let raw = SOCKET(socket.as_raw_socket() as usize);
    if unsafe { setsockopt(raw, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, Some(&on)) } != 0 {
        return false;
    }
    socket.bind(&SocketAddr::from((address, port)).into()).is_ok()
}

// ------------------------------------------------------------------------- shell and time

/// Open a URL, folder or file with whatever Windows uses for it.
pub fn shell_open(target: impl AsRef<OsStr>) -> io::Result<()> {
    let target = wide(target);
    let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// `2026-11-30 13:05:09` in local time, for the log headers.
pub fn local_timestamp() -> String {
    let now = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}
