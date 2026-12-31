//! Starts programs through WMI, because MCP clients often keep the server in a Job Object that kills its children
//! together with the server.
use std::path::Path;

use windows::{
    Win32::System::{Com::*, Variant::VARIANT, Wmi::*},
    core::{BSTR, w},
};

use crate::uia::{Res, fail};

/// The program as CreateProcess sees it: if quoted, up to the next quote, otherwise up to the first space.
fn program(command: &str) -> &str {
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => command.split_whitespace().next(),
    }
    .unwrap_or_default()
}

pub fn launch(command: &str, cwd: Option<String>) -> Res<u32> {
    let command = command.trim();
    if command.is_empty() {
        return fail("Empty command");
    }
    let cwd = cwd.or_else(|| {
        let exe = Path::new(program(command));
        let dir = std::path::absolute(exe).ok()?.parent()?.to_string_lossy().into_owned();
        exe.is_file().then_some(dir)
    });
    let (code, pid) = unsafe { create(command, cwd.as_deref())? };
    if code != 0 {
        return fail(format!("Not started, WMI code {code} (2/3 access denied, 9 path not found)"));
    }
    Ok(pid)
}

unsafe fn create(command: &str, cwd: Option<&str>) -> windows::core::Result<(u32, u32)> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let none = BSTR::new();
        let wmi = locator.ConnectServer(&BSTR::from("ROOT\\CIMV2"), &none, &none, &none, 0, &none, None)?;
        // 10 = RPC_C_AUTHN_WINNT; without impersonation WMI refuses to create a process
        CoSetProxyBlanket(&wmi, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        let (class_name, method) = (BSTR::from("Win32_Process"), BSTR::from("Create"));
        let mut class = None;
        wmi.GetObject(&class_name, WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)?;
        let mut signature = None;
        class.ok_or_else(windows::core::Error::empty)?.GetMethod(w!("Create"), 0, &mut signature, &mut None)?;
        let input = signature.ok_or_else(windows::core::Error::empty)?.SpawnInstance(0)?;
        input.Put(w!("CommandLine"), 0, &VARIANT::from(command), 0)?;
        if let Some(cwd) = cwd {
            input.Put(w!("CurrentDirectory"), 0, &VARIANT::from(cwd), 0)?;
        }
        let mut output = None;
        wmi.ExecMethod(&class_name, &method, WBEM_GENERIC_FLAG_TYPE(0), None, &input, Some(&mut output), None)?;
        let output = output.ok_or_else(windows::core::Error::empty)?;
        let get = |name| {
            let mut v = VARIANT::default();
            output.Get(name, 0, &mut v, None, None).and_then(|()| u32::try_from(&v))
        };
        Ok((get(w!("ReturnValue"))?, get(w!("ProcessId")).unwrap_or(0))) // the PID is empty if there is no process
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_is_parsed_like_create_process() {
        assert_eq!(program(r#""C:\my app\a.exe" --x "y z""#), r"C:\my app\a.exe");
        assert_eq!(program("notepad file.txt"), "notepad");
    }
}
