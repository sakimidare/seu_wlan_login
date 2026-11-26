use clap::ValueEnum;
use regex::Regex;
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::io::Write;
use thiserror::Error;

#[derive(ValueEnum, Copy, Clone, Debug, PartialEq)]
#[clap(rename_all = "kebab-case")]
pub enum Mode {
    Cli,
    Env,
    Inter,
}

#[derive(Error, Debug)]
pub enum InfoError {
    #[error("error reading credentials interactively: {0}")]
    IoError(#[from] io::Error),
    #[error("username is not provided: {0}")]
    UsernameNotProvidedError(String),
    #[error("password is not provided: {0}")]
    PasswordNotProvidedError(String),
}

#[derive(Error, Debug)]
pub enum LoginError {
    #[error("failed to connect to login site: {0}")]
    NetworkError(#[from] reqwest::Error),
    #[error("response was {0}: {1}")]
    CodeError(u16, String),
    #[error("parsing GET text error")]
    ParseError,
    #[error("parsing json error: {0}")]
    JsonError(#[from] serde_json::Error),
    #[error("you have already logged in")]
    AlreadyLoginError,
    #[error("login failed: {0}")]
    LoginFailedError(String),
    #[error("unknown error")]
    UnknownError,
}

#[derive(Deserialize, Debug)]
pub struct WlanStatus {
    /// 认证结果: 0 为未登录，1 为已登录
    pub result: i32,
    /// 当前内网分配的 IPv4 地址
    pub v46ip: String,

    /// 已上网时长（s）
    pub time: Option<u64>,
    /// 本次已使用流量 (KB)
    pub flow: Option<u64>,
    /// 网费余额 (单位是0.0001元)
    pub fee: Option<u32>,

    /// 一卡通号
    pub uid: Option<String>,
    /// 姓名
    #[serde(rename = "NID")]
    pub nid: Option<String>,

    /// 上线时间
    pub stime: Option<String>,
    /// 状态更新时间
    pub etime: Option<String>,

    /// 其他字段
    #[serde(flatten)]
    pub _extra_field: HashMap<String, Value>,
}

pub struct LoginResult {
    pub success: bool,
    pub message: String,
}

pub fn get_account_interactively() -> Result<String, InfoError> {
    print!("Input your username: ");
    io::stdout().flush()?;
    let mut buffer = String::new();
    io::stdin().read_line(&mut buffer)?;
    Ok(buffer.trim().to_string())
}

pub fn get_password_interactively() -> Result<String, InfoError> {
    let password = rpassword::prompt_password("Input your password: ")?;
    Ok(password)
}

pub fn get_wlan_status(client: &Client, debug: bool) -> Result<WlanStatus, LoginError> {
    let pattern = Regex::new(r"\{.*}").unwrap();

    let wlan_res = client
        .get("https://w.seu.edu.cn/drcom/chkstatus?callback=dr1002")
        .send()?;

    let wlan_code = wlan_res.status();
    if !wlan_code.is_success() {
        return Err(LoginError::CodeError(
            wlan_code.as_u16(),
            wlan_code.canonical_reason().unwrap_or_default().to_string(),
        ));
    };
    let text = wlan_res.text()?;

    if debug {
        eprintln!("[DEBUG] raw status response: {text}");
    }

    match pattern.find(text.as_str()) {
        Some(matched) => {
            let status = serde_json::from_str::<WlanStatus>(matched.as_str())?;
            if debug {
                eprintln!("[DEBUG] parsed wlan status: {status:#?}");
            }
            Ok(status)
        }
        None => Err(LoginError::ParseError),
    }
}

/// Find the interface that owns `ip` and return its MAC without separators.
pub fn get_mac_for_ip(ip: &str) -> Option<String> {
    let out = std::process::Command::new("ip")
        .args(["-4", "-o", "addr", "show"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let needle = format!("inet {ip}/");
    for line in text.lines() {
        if line.contains(&needle) {
            let iface = line.split_whitespace().nth(1)?.trim_end_matches(':');
            let mac = std::fs::read_to_string(format!("/sys/class/net/{iface}/address")).ok()?;
            return Some(mac.trim().replace(':', ""));
        }
    }
    None
}

/// Log in through the DrCOM ACSetting interface used by the current SEU portal.
#[allow(clippy::too_many_arguments)]
pub fn login_query(
    account: &str,
    password: &str,
    v46ip: &str,
    mac: &str,
    acip: &str,
    acname: &str,
    server: &str,
    client: &Client,
    debug: bool,
) -> Result<LoginResult, LoginError> {
    let url = format!(
        "http://{server}:801/eportal/?c=ACSetting&a=Login&protocol=http:&hostname={server}\
         &iTermType=1&wlanuserip={v46ip}&wlanacip={acip}&wlanacname={acname}&mac={mac}\
         &ip={v46ip}&enAdvert=0&queryACIP=0&loginMethod=1&url=drappall"
    );

    let form = [
        ("DDDDD", account),
        ("upass", password),
        ("R1", "0"),
        ("R2", "0"),
        ("R3", "0"),
        ("R6", "0"),
        ("para", "00"),
        ("0MKKey", "123456"),
        ("buttonClicked", ""),
        ("redirect_url", ""),
        ("err_flag", ""),
        ("username", ""),
        ("password", ""),
        ("user", ""),
        ("cmd", ""),
        ("Login", ""),
    ];

    if debug {
        eprintln!("[DEBUG] login request: POST {url}");
        for (key, value) in form {
            let shown = if key == "upass" { "******" } else { value };
            eprintln!("  {key} = {shown}");
        }
    }

    let login_res = client.post(&url).form(&form).send()?;

    let login_code = login_res.status();
    if !login_code.is_success() {
        return Err(LoginError::CodeError(
            login_code.as_u16(),
            login_code.canonical_reason().unwrap_or_default().to_string(),
        ));
    };
    let text = login_res.text()?;

    if debug {
        eprintln!("[DEBUG] raw login response: {text}");
    }

    let success = text.contains("Dr.COMWebLoginID_3.htm") || text.contains("Login succeed");

    let message = if success {
        "Login succeed.".to_string()
    } else if text.contains("Dr.COMWebLoginID_2.htm") {
        "username or password error".to_string()
    } else {
        text.lines()
            .map(str::trim)
            .find(|line| {
                !line.is_empty()
                    && !line.starts_with('<')
                    && !line.starts_with("//")
                    && !line.contains("javascript")
            })
            .unwrap_or("unknown error")
            .to_string()
    };

    Ok(LoginResult { success, message })
}

#[allow(clippy::too_many_arguments)]
pub fn login(
    account: &str,
    password: &str,
    mac_override: Option<&str>,
    acip: &str,
    acname: &str,
    server: &str,
    client: &Client,
    debug: bool,
    force: bool,
) -> Result<WlanStatus, LoginError> {
    let wlan_status = get_wlan_status(client, debug)?;
    match wlan_status.result {
        1 if !force => return Err(LoginError::AlreadyLoginError),
        0 | 1 => (),
        _ => return Err(LoginError::UnknownError),
    };

    let mac = match mac_override {
        Some(mac) if !mac.is_empty() => mac.trim().replace(':', ""),
        _ => get_mac_for_ip(&wlan_status.v46ip).unwrap_or_default(),
    };

    if debug {
        eprintln!(
            "[DEBUG] using mac={mac}, ac={acname} ({acip}), server={server}, ip={}",
            wlan_status.v46ip
        );
    }

    let result = login_query(
        account,
        password,
        &wlan_status.v46ip,
        &mac,
        acip,
        acname,
        server,
        client,
        debug,
    )?;

    if !result.success {
        return Err(LoginError::LoginFailedError(result.message));
    }

    let final_status = get_wlan_status(client, debug)?;
    if debug {
        eprintln!("[DEBUG] login successful, final status: {final_status:#?}");
    }
    Ok(final_status)
}
