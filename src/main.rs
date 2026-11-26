use clap::Parser;
use reqwest::blocking::Client;
use seu_wlan_login::{
    InfoError, Mode, get_account_interactively, get_password_interactively, login,
};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    #[arg(short, long, value_enum, default_value_t = Mode::Env)]
    mode: Mode,

    #[arg(short, long)]
    account: Option<String>,

    #[arg(short, long)]
    password: Option<String>,

    #[arg(short, long)]
    debug: bool,

    /// Interface whose MAC is used for authentication (e.g. apclix0).
    #[arg(short, long)]
    interface: Option<String>,

    /// Bind the HTTP client to this source IPv4 address.
    #[arg(long)]
    src_ip: Option<String>,

    /// Override the MAC address (colons are optional).
    #[arg(long)]
    mac: Option<String>,

    /// Attempt authentication even if the status says already logged in.
    #[arg(long)]
    force: bool,

    /// AC IP used by the portal (default: auto-detect, then 10.80.175.1).
    #[arg(long)]
    ac_ip: Option<String>,

    /// AC name used by the portal (default: auto-detect, then Huawei).
    #[arg(long)]
    ac_name: Option<String>,

    /// Portal server IP (default: resolve w.seu.edu.cn).
    #[arg(long)]
    server: Option<String>,
}

impl Args {
    fn resolve_credentials(&self) -> Result<(String, String), InfoError> {
        let account = match self.mode {
            Mode::Cli => self.account.clone().ok_or_else(|| {
                InfoError::UsernameNotProvidedError(
                    "mode is 'cli' but --account was not provided.".to_string(),
                )
            }),
            Mode::Env => std::env::var("SEU_WLAN_ACCOUNT").map_err(|_| {
                InfoError::UsernameNotProvidedError(
                    "environment variable 'SEU_WLAN_ACCOUNT' not found.".to_string(),
                )
            }),
            Mode::Inter => get_account_interactively(),
        }?;

        let password = match self.mode {
            Mode::Cli => self.password.clone().ok_or_else(|| {
                InfoError::PasswordNotProvidedError(
                    "mode is 'cli' but --password was not provided.".to_string(),
                )
            }),
            Mode::Env => std::env::var("SEU_WLAN_PASSWORD").map_err(|_| {
                InfoError::PasswordNotProvidedError(
                    "environment variable 'SEU_WLAN_PASSWORD' not found.".to_string(),
                )
            }),
            Mode::Inter => get_password_interactively(),
        }?;

        Ok((account, password))
    }
}

fn resolve_server() -> String {
    use std::net::ToSocketAddrs;

    match ("w.seu.edu.cn", 801u16).to_socket_addrs() {
        Ok(addrs) => addrs
            .filter(|addr| addr.is_ipv4())
            .map(|addr| addr.ip().to_string())
            .next()
            .unwrap_or_else(|| "10.80.128.2".to_string()),
        Err(_) => "10.80.128.2".to_string(),
    }
}

fn param_from_url(url: &str, key: &str) -> Option<String> {
    let mut result = None;
    for part in url.split(['?', '&']) {
        if let Some((k, v)) = part.split_once('=')
            && k == key
            && !v.is_empty()
        {
            result = Some(v.to_string());
        }
    }
    result
}

/// Best-effort discovery of the serving AC from the captive-portal redirect.
fn discover_ac(acip: Option<String>, acname: Option<String>) -> (String, String) {
    let mut acip = acip;
    let mut acname = acname;

    if acip.is_none() || acname.is_none() {
        let probe = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build();
        if let Ok(probe) = probe
            && let Ok(resp) = probe.get("http://www.baidu.com").send()
            && let Some(location) = resp
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
        {
            if acip.is_none() {
                acip = param_from_url(location, "wlanacip");
            }
            if acname.is_none() {
                acname = param_from_url(location, "wlanacname");
            }
        }
    }

    (
        acip.unwrap_or_else(|| "10.80.175.1".to_string()),
        acname.unwrap_or_else(|| "Huawei".to_string()),
    )
}

fn main() {
    let args = Args::parse();
    let (account, password) = match args.resolve_credentials() {
        Ok(creds) => creds,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    let mac = if let Some(mac) = args.mac {
        Some(mac)
    } else if let Some(interface) = &args.interface {
        std::fs::read_to_string(format!("/sys/class/net/{interface}/address"))
            .ok()
            .map(|mac| mac.trim().replace(':', ""))
    } else {
        None
    };

    let src_ip = args.src_ip.or_else(|| {
        let interface = args.interface.as_ref()?;
        let output = std::process::Command::new("ip")
            .args(["-4", "-o", "addr", "show", interface])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        text.split_whitespace()
            .find(|field| {
                field.contains('/')
                    && field
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false)
            })
            .map(|field| field.split('/').next().unwrap_or(field).to_string())
    });

    let server = args.server.unwrap_or_else(resolve_server);
    let (acip, acname) = discover_ac(args.ac_ip, args.ac_name);

    if args.debug {
        eprintln!("[DEBUG] server={server}, acip={acip}, acname={acname}, src_ip={src_ip:?}");
    }

    let mut builder = Client::builder();
    if let Some(src_ip) = &src_ip
        && let Ok(addr) = src_ip.parse::<std::net::IpAddr>()
    {
        builder = builder.local_address(addr);
    }
    let client = builder.build().unwrap_or_else(|e| {
        eprintln!("failed to build HTTP client: {e}");
        std::process::exit(1);
    });

    login(
        &account,
        &password,
        mac.as_deref(),
        &acip,
        &acname,
        &server,
        &client,
        args.debug,
        args.force,
    )
    .unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });

    println!("Login successful!");
}
