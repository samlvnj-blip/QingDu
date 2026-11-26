const SERVICE: &str = "app.qingdu.reader";

fn system_error(error: &keyring::Error) -> String {
    let description = match error {
        keyring::Error::BadEncoding(_) => "存储的密码数据编码异常".to_string(),
        keyring::Error::NoEntry => "没有找到条目".to_string(),
        keyring::Error::NoStorageAccess(error) | keyring::Error::PlatformFailure(error) => {
            short_text(&error.to_string())
        }
        keyring::Error::Invalid(attr, reason) => format!("{attr}: {reason}"),
        keyring::Error::TooLong(name, max) => format!("{name} 超过长度限制 {max}"),
        keyring::Error::Ambiguous(_) => "存在多个同名凭据".to_string(),
        _ => "未知错误".to_string(),
    };
    format!("系统返回:{description}")
}

fn short_text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}

fn account(server_id: &str, username: &str) -> String {
    format!("talebook:{server_id}:{username}")
}
fn komga_account(server_id: &str, username: Option<&str>, api_key: bool) -> String {
    if api_key {
        format!("komga:{server_id}:apikey")
    } else {
        format!("komga:{server_id}:{}", username.unwrap_or(""))
    }
}
fn set_account(account: &str, password: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    if entry.set_password(password).is_err() {
        let _ = entry.delete_credential();
        entry
            .set_password(password)
            .map_err(|error| format!("无法保存密码到系统钥匙串({})", system_error(&error)))?;
    }
    Ok(())
}
fn get_account(account: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    match entry.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("无法读取系统钥匙串中的凭据({})", system_error(&e))),
    }
}
fn delete_account(account: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(SERVICE, account)
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("无法删除系统钥匙串中的凭据({})", system_error(&e))),
    }
}
pub fn set_komga_credential(
    server_id: &str,
    username: Option<&str>,
    api_key: bool,
    value: &str,
) -> Result<(), String> {
    set_account(&komga_account(server_id, username, api_key), value)
}
pub fn get_komga_credential(
    server_id: &str,
    username: Option<&str>,
    api_key: bool,
) -> Result<Option<String>, String> {
    get_account(&komga_account(server_id, username, api_key))
}
pub fn delete_komga_credential(
    server_id: &str,
    username: Option<&str>,
    api_key: bool,
) -> Result<(), String> {
    delete_account(&komga_account(server_id, username, api_key))
}
pub fn set_password(server_id: &str, username: &str, password: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(SERVICE, &account(server_id, username))
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    if entry.set_password(password).is_err() {
        // Some platform stores cannot overwrite an existing credential in place.
        // Error text is produced from keyring::Error only; the password is never formatted.
        let delete_error = match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => None,
            Err(error) => Some(error),
        };
        if let Err(error) = entry.set_password(password) {
            let detail = delete_error
                .map(|delete_error| {
                    format!(
                        "删除旧凭据失败:{}；重试失败:{}",
                        system_error(&delete_error),
                        system_error(&error)
                    )
                })
                .unwrap_or_else(|| system_error(&error));
            return Err(format!("无法保存密码到系统钥匙串({detail})"));
        }
    }
    Ok(())
}
pub fn get_password(server_id: &str, username: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(SERVICE, &account(server_id, username))
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    match entry.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(format!(
            "无法读取系统钥匙串中的密码({})",
            system_error(&error)
        )),
    }
}
pub fn delete_password(server_id: &str, username: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(SERVICE, &account(server_id, username))
        .map_err(|error| format!("无法访问系统钥匙串({})", system_error(&error)))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(format!(
            "无法删除系统钥匙串中的密码({})",
            system_error(&error)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{komga_account, system_error};

    #[test]
    fn bad_encoding_never_exposes_password_bytes() {
        let error = keyring::Error::BadEncoding(b"secret-pass".to_vec());
        let message = system_error(&error);
        let decimal_bytes = b"secret-pass"
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ");

        assert!(!message.contains("secret"), "{message}");
        assert!(!message.contains("115, 101"), "{message}");
        assert!(!message.contains(&decimal_bytes), "{message}");
        assert!(message.contains("存储的密码数据编码异常"), "{message}");
    }
    #[test]
    fn komga_accounts_are_namespaced() {
        assert_eq!(
            komga_account("srv", Some("reader"), false),
            "komga:srv:reader"
        );
        assert_eq!(komga_account("srv", None, true), "komga:srv:apikey");
    }
}
