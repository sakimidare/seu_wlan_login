# seu_wlan_login

东南大学校园网自动登录命令行工具。

> 2026-11 更新：学校门户已从旧的 DrCOM `Portal` 接口切换为
> **DrCOM ACSetting** 接口（`http://<server>:801/eportal/?c=ACSetting&a=Login`）。
> 本工具已适配新接口。

## 特性

- 三种凭据获取模式：命令行参数、环境变量、交互式输入
- 密码交互式输入时不回显（基于 `rpassword`）
- 自动查询当前分配的内网 IP 并完成认证
- 自动解析门户服务器地址，并支持从强制跳转中识别 AC 地址
- 支持指定网卡 / 源 IP / MAC，便于多网卡或双 WAN 环境
- `--debug` 模式打印完整的登录后状态信息

## 快捷登录 (免安装)

直接将下列命令粘贴到命令行。

```bash
ACCOUNT='你的一卡通号'; PASSWORD='你的校园网密码'
STATUS=$(curl -s "https://w.seu.edu.cn/drcom/chkstatus?callback=dr1002")
RESULT=$(echo "$STATUS" | grep -oP '"result":\K[0-9]+' | head -1)

if [ "$RESULT" = "1" ]; then
  echo "✅ 账号已在线，无需重复登录"
  echo "$STATUS" | grep -oP '"(v4ip|ss1)":"\K[^"]*' | paste - -
else
  IP=$(echo "$STATUS" | grep -oP '"v4ip":"\K[^"]*' | head -1)
  MAC=$(echo "$STATUS" | grep -oP '"ss1":"\K[^"]*' | head -1 | tr '[:lower:]' '[:upper:]' | tr -d ':')
  # AC 地址/名称在 chkstatus 中未必存在，优先从登录跳转或默认值取
  ACIP=$(echo "$STATUS" | grep -oP '"acip":"\K[^"]*' | head -1)
  ACNAME=$(echo "$STATUS" | grep -oP '"acname":"\K[^"]*' | head -1)
  ACIP=${ACIP:-10.80.175.1}
  ACNAME=${ACNAME:-Huawei}

  echo "IP=$IP MAC=$MAC ACIP=$ACIP ACNAME=$ACNAME"

  RESP=$(curl -s -X POST "http://w.seu.edu.cn:801/eportal/?c=ACSetting&a=Login" \
    --data-urlencode "DDDDD=$ACCOUNT" \
    --data-urlencode "upass=$PASSWORD" \
    --data-urlencode "wlan_user_ip=$IP" \
    --data-urlencode "wlan_user_mac=$MAC" \
    --data-urlencode "wlan_ac_ip=$ACIP" \
    --data-urlencode "wlan_ac_name=$ACNAME" \
    --data-urlencode "jsVersion=3.0" \
    --data-urlencode "v=1.0")
  echo "$RESP" | grep -qE "Dr\.COMWebLoginID_3\.htm|Login succeed" \
    && echo "✅ 登录成功" || { echo "❌ 登录失败"; echo "$RESP"; }
fi
```

## 安装

```bash
cargo build --release
```

生成的可执行文件位于 `target/release/seu_wlan_login`，可复制到 `PATH` 中使用。

OpenWrt（aarch64 musl）静态交叉编译示例：

```bash
cargo build --release --target aarch64-unknown-linux-musl
```

## 用法

```
seu_wlan_login [OPTIONS]
```

### 选项

| 选项 | 说明 |
|---|---|
| `-m, --mode <MODE>` | 凭据获取模式：`cli` / `env` / `inter`，默认 `env` |
| `-a, --account <ACCOUNT>` | 一卡通账号（`cli` 模式必填） |
| `-p, --password <PASSWORD>` | 密码（`cli` 模式必填） |
| `-d, --debug` | 登录成功后打印完整状态信息 |
| `-i, --interface <IFACE>` | 指定网卡，读取其 MAC 作为认证 MAC |
| `--src-ip <IP>` | 将 HTTP 客户端绑定到该源 IPv4（未指定时由 `--interface` 自动推导） |
| `--mac <MAC>` | 直接指定 MAC（可带冒号） |
| `--ac-ip <IP>` | 指定 AC 地址（默认自动识别，失败时用 `10.80.175.1`） |
| `--ac-name <NAME>` | 指定 AC 名称（默认自动识别，失败时用 `Huawei`） |
| `--server <IP>` | 指定门户服务器（默认解析 `w.seu.edu.cn`） |
| `--force` | 即使状态为已登录也重新发起认证 |

### 凭据获取模式

**cli 模式**：

```bash
seu_wlan_login --mode cli --account 213123456 --password mypassword
```

**env 模式**（默认）：

```bash
export SEU_WLAN_ACCOUNT=213123456
export SEU_WLAN_PASSWORD=mypassword
seu_wlan_login
```

**inter 模式**：运行时交互式输入，密码不回显。

```bash
seu_wlan_login --mode inter
```

### 多网卡 / 双 WAN

指定网卡（同时用于读取 MAC 和绑定源 IP）：

```bash
seu_wlan_login -m inter -i apclix0
```

> 注意：若路由器使用 mwan3 做多 WAN 负载均衡，内核可能把本机发出的
> 请求标记到另一条链路，并被 MASQUERADE 改写源地址，导致
> `wlan_user_ip` 与实际出口不一致。此时建议直接用
> `curl --interface <iface>` 发起登录（参考路由器的
> `/usr/bin/seu_wlan_autologin.sh`），或临时停用 mwan3。

## 工作原理

1. 请求 `https://w.seu.edu.cn/drcom/chkstatus?callback=dr1002` 查询当前认证状态并获取内网 IPv4 地址。
2. 若已登录（`result == 1`）则报错退出（`--force` 可跳过）。
3. 向 `http://<server>:801/eportal/?c=ACSetting&a=Login` 以表单方式提交账号、密码、内网 IP、MAC 与 AC 地址。
4. 响应包含 `Dr.COMWebLoginID_3.htm` / `Login succeed` 即视为成功；随后再次查询状态并返回。

## 注意事项

1. 请关闭所有代理和 VPN。
2. 如果遇到奇怪的解码问题，请使用 `--debug` 输出每一步信息进行排查。
3. 提交 Issue / PR 或分享调试信息时，请注意隐藏个人信息。

# 免责声明

本项目仅供个人学习与交流使用，请遵守学校的校园网使用规定及相关法律法规。
使用本工具产生的一切后果由使用者自行承担。
