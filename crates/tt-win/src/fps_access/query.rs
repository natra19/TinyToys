//! Read-only questions about the account and the group.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NetApiBufferFree, NetLocalGroupGetMembers,
};
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, EqualSid, GetSidIdentifierAuthority,
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupAccountSidW, PSID,
    SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser, WinBuiltinPerfLoggingUsersSid,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::{AccessChange, AccessError, Request, command};
use crate::OsError;
use crate::handle::{OwnedHandle, wide};

/// A SID in an aligned buffer of `SECURITY_MAX_SID_SIZE` bytes or more.
pub(super) struct Sid([u64; 9]);

impl Sid {
    /// S-1-5-32-559.
    pub(super) fn performance_log_users() -> Result<Self, OsError> {
        let mut sid = Self([0; 9]);
        let mut length = size_of_val(&sid.0) as u32;
        // SAFETY: the buffer is passed with its size in bytes.
        unsafe {
            CreateWellKnownSid(
                WinBuiltinPerfLoggingUsersSid,
                None,
                Some(PSID(sid.0.as_mut_ptr().cast())),
                &mut length,
            )
        }?;
        Ok(sid)
    }

    fn psid(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }
}

/// The `TOKEN_USER` of this process; the SID it points to lies in the same buffer.
struct OwnUser(Vec<u64>);

impl OwnUser {
    fn read() -> Result<Self, OsError> {
        let mut token = HANDLE::default();
        // SAFETY: the pseudo handle needs no closing; `token` is a valid out pointer.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
        let token = OwnedHandle(token);
        // A TOKEN_USER and the largest SID fit in this.
        let mut buffer = vec![0u64; 16];
        let mut length = 0;
        // SAFETY: the buffer is passed with its size in bytes.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                size_of_val(buffer.as_slice()) as u32,
                &mut length,
            )
        }?;
        Ok(Self(buffer))
    }

    fn sid(&self) -> PSID {
        // SAFETY: `read` filled the buffer with a TOKEN_USER.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

/// `(domain, name)` as Windows resolves them, localized.
fn lookup(sid: PSID) -> Result<(String, String), OsError> {
    let (mut name, mut domain) = ([0u16; 512], [0u16; 512]);
    let (mut name_length, mut domain_length) = (512u32, 512u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: `sid` is valid and both buffers have the stated length.
    unsafe {
        LookupAccountSidW(
            None,
            sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut kind,
        )
    }?;
    Ok((
        String::from_utf16_lossy(&domain[..domain_length as usize]),
        String::from_utf16_lossy(&name[..name_length as usize]),
    ))
}

fn group_name(group: &Sid) -> Result<String, OsError> {
    Ok(lookup(group.psid())?.1)
}

/// From the system, not from an environment variable that the user can change.
fn system_directory() -> Result<String, OsError> {
    let mut directory = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetSystemDirectoryW(Some(&mut directory)) } as usize;
    if length == 0 || length >= directory.len() {
        return Err(OsError::from_thread());
    }
    Ok(String::from_utf16_lossy(&directory[..length]))
}

/// `net.exe` refuses to add longer names (Microsoft KB 324639).
const NET_NAME_LIMIT: usize = 20;
/// Entra ID account SIDs are S-1-12-1-...
const ENTRA_AUTHORITY: (u8, u32) = (12, 1);

/// The identifier authority's last byte and the first sub-authority.
fn authority(sid: PSID) -> (u8, u32) {
    // SAFETY: `sid` is a valid SID; the returned pointers point into it, and the first
    // sub-authority is read only if there is one.
    unsafe {
        let authority = (*GetSidIdentifierAuthority(sid)).Value[5];
        let first = if *GetSidSubAuthorityCount(sid) > 0 {
            *GetSidSubAuthority(sid, 0)
        } else {
            0
        };
        (authority, first)
    }
}

/// Whether `net.exe` can be given this account.
pub(super) fn is_supported(authority: (u8, u32), name: &str, group: &str, account: &str) -> bool {
    authority != ENTRA_AUTHORITY
        && name.encode_utf16().count() <= NET_NAME_LIMIT
        && command::parameters(group, account, AccessChange::Add).is_some()
}

/// The account is the one of this process's token, whoever approves the prompt.
pub(super) fn request() -> Result<Request, AccessError> {
    let user = OwnUser::read()?;
    let (domain, name) = lookup(user.sid())?;
    let group = group_name(&Sid::performance_log_users()?)?;
    let account = if domain.is_empty() {
        name.clone()
    } else {
        format!(r"{domain}\{name}")
    };
    Ok(Request {
        system_directory: system_directory()?,
        supported: is_supported(authority(user.sid()), &name, &group, &account),
        group,
        account,
        redirected: false,
        owner: None,
    })
}

/// Enabled in the token: a deny-only or absent group does not count.
pub(super) fn is_in_token(group: &Sid) -> Result<bool, OsError> {
    let mut member = BOOL::default();
    // SAFETY: the SID is valid and `member` is a valid out pointer.
    unsafe { CheckTokenMembership(None, group.psid(), &mut member) }?;
    Ok(member.as_bool())
}

/// Whether the account itself is listed in the local group.
pub(super) fn is_direct_member(group: &Sid) -> Result<bool, AccessError> {
    let user = OwnUser::read()?;
    let name = wide(&group_name(group)?);
    let mut data: *mut u8 = std::ptr::null_mut();
    let (mut read, mut total) = (0u32, 0u32);
    // SAFETY: the name is NUL-terminated and the out pointers are valid. With the preferred
    // length every entry comes in one call.
    let status = unsafe {
        NetLocalGroupGetMembers(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            0,
            &mut data,
            MAX_PREFERRED_LENGTH,
            &mut read,
            &mut total,
            None,
        )
    };
    let members = MemberList(data);
    if status != 0 {
        return Err(AccessError::Group(status));
    }
    // An empty group may give no buffer at all.
    if members.0.is_null() {
        return Ok(false);
    }
    // SAFETY: level 0 returns `read` entries of this type, alive until `members` drops.
    let entries = unsafe {
        std::slice::from_raw_parts(members.0.cast::<LOCALGROUP_MEMBERS_INFO_0>(), read as usize)
    };
    Ok(entries.iter().any(|entry| {
        // SAFETY: both point to valid SIDs.
        unsafe { EqualSid(entry.lgrmi0_sid, user.sid()) }.is_ok()
    }))
}

/// A buffer of a NetManagement call.
struct MemberList(*mut u8);

impl Drop for MemberList {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by the call that returned it, freed once.
            unsafe { NetApiBufferFree(Some(self.0.cast_const().cast())) };
        }
    }
}
