use super::{Item, Result};
use anyhow::bail;

pub(super) struct Backend;

#[repr(u8)]
enum Operation {
    Preflight,
    Add,
    Present,
    Read,
    Remove,
}

pub(super) fn preflight() -> Result<()> {
    call(Operation::Preflight, "", "", &[]).map(|_| ())
}

impl super::Backend for Backend {
    fn add(&mut self, account: &str, owner: &str, key: &str) -> Result<Vec<u8>> {
        call(Operation::Add, account, owner, key.as_bytes())
    }

    fn present(&mut self, item: &Item) -> Result<bool> {
        match call(
            Operation::Present,
            &item.account,
            &item.owner,
            &item.reference,
        )?
        .as_slice()
        {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => bail!("Unexpected Keychain response."),
        }
    }

    fn read(&mut self, item: &Item) -> Result<String> {
        let data = call(Operation::Read, &item.account, &item.owner, &item.reference)?;
        String::from_utf8(data).map_err(|_| anyhow::anyhow!("Invalid mock credential."))
    }

    fn remove(&mut self, item: &Item) -> Result<()> {
        call(
            Operation::Remove,
            &item.account,
            &item.owner,
            &item.reference,
        )
        .map(|_| ())
    }
}

#[cfg(test)]
fn call(_: Operation, _: &str, _: &str, _: &[u8]) -> Result<Vec<u8>> {
    bail!("Keychain is disabled in Rust tests.")
}

#[cfg(not(test))]
fn call(op: Operation, account: &str, owner: &str, input: &[u8]) -> Result<Vec<u8>> {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn nervbot_test_item(
            op: u8,
            bundle: *const c_char,
            service: *const c_char,
            account: *const c_char,
            owner: *const c_char,
            input: *const u8,
            size: usize,
            out: *mut u8,
            capacity: usize,
        ) -> i32;
    }
    let bundle = CString::new(crate::identity::BUNDLE_ID)?;
    let service = CString::new(crate::identity::keychain_service()?)?;
    let account = CString::new(account)?;
    let owner = CString::new(owner)?;
    let mut output = [0; 1024];
    // SAFETY: all strings are NUL-terminated, input and output are disjoint live slices.
    // The synchronous adapter checks capacity before copying and retains no pointers.
    let status = unsafe {
        nervbot_test_item(
            op as u8,
            bundle.as_ptr(),
            service.as_ptr(),
            account.as_ptr(),
            owner.as_ptr(),
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
        )
    };
    match status {
        0..=1024 => Ok(output[..status as usize].to_vec()),
        -34018 => bail!("Test app lacks its dedicated Data Protection Keychain entitlement."),
        -25308 => bail!("Keychain interaction required. Stop this run."),
        -25299 => bail!("Duplicate Keychain item. Stop this run."),
        _ => bail!("Test Keychain refused the operation ({status})."),
    }
}
