# NodeProxy 0.1.2

用于集中管理自有及经授权的 Linux 服务器。主控 A 提供中文网页、PostgreSQL 数据库、安装包和 HTTPS 入口。每台节点服务器通过 Rust Agent 主动连接 A，使用本机 gRPC 管理 Xray-core。一次批量操作只涉及一台服务器。支持批量开通、SOCKS5 落地、订阅分组和手工记账。

## 在服务器 A 部署

准备一台 Debian 12/13 或 Ubuntu 22.04/24.04 主机（AMD64 或 ARM64）。将面板域名的 A 记录指向服务器 A 的公网 IPv4 地址。如果配置了 AAAA 记录，请确认 IPv6 同样可达。确保 TCP 80 和 443 端口未被占用且允许公网访问，并允许 WebSocket 长连接。

### 一键安装或从 v0.1.0、v0.1.1 升级

**仅在服务器 A 执行。** 确认已安装 `curl`，用 root 登录后运行以下命令。使用普通账号时，将末尾的 `| bash` 改为 `| sudo bash`。

```bash
curl -fsSL https://github.com/Missganggang/NodeProxy/releases/download/v0.1.2/install-panel.sh | bash
```

按提示输入已解析的面板域名，例如 `panel.example.com`，无需填写 `https://`、端口或路径。脚本会校验安装包的 SHA-256，按需安装 Docker 和 Compose，并将主控部署到 `/opt/nodeproxy-panel`。使用同一域名重复执行会保留已有配置。

首次安装成功后，打开终端显示的面板网址，使用 `admin` 和随机初始密码登录。接入 B、C、D 时，请在面板「服务器管理」中为每台服务器单独生成安装命令。

**原来通过 v0.1.0 或 v0.1.1 一键命令安装的主控**，请先在「系统设置」备份，异地保存备份和原 `.env`，再在 A 执行上面的命令。脚本会备份原程序文件，沿用已有域名、`.env`、数据库卷和 `backups/`，重建主控期间面板会短暂断开。手动安装的主控请按下文「备份、恢复与升级」操作。已有节点可继续运行，旧版用过的一次性令牌无法恢复，升级后从原服务器详情复制一次新的永久命令即可。

要使用 SOCKS5 落地，先升级 A，再逐台升级已安装的 B、C、D。每台节点服务器都要更新 Agent 和 Xray 配置，过程中会短暂断开。在已安装的节点服务器用 root 执行下方命令，下载时显示进度。

```bash
curl -fsSL https://github.com/Missganggang/NodeProxy/releases/download/v0.1.2/update.sh | bash
```

如果节点尚未安装成功，请在 A 的「服务器管理」中复制该服务器的安装命令，在目标机执行。v0.1.2 会在 `NP_FETCH` 后显示下载进度，持续 45 秒低于 512 B/s 会触发超时重试。安装命令含永久令牌，请勿公开。

### 手动安装

如需手动部署，先安装 Docker Engine、Compose v2（支持 `--wait`）、OpenSSL 和 Bash。从 [GitHub Releases v0.1.2](https://github.com/Missganggang/NodeProxy/releases/tag/v0.1.2) 下载 `NodeProxy-0.1.2-linux.tar.gz` 和 `SHA256SUMS`，上传到 A 的同一目录。用自己的域名替换示例域名。

```bash
grep 'linux.tar.gz$' SHA256SUMS | sha256sum -c -
tar -xzf NodeProxy-0.1.2-linux.tar.gz
cd NodeProxy
sudo bash deploy.sh panel.example.com
```

### 首次登录与维护

两种安装方式都会生成权限为 0600 的 `.env`，启动 PostgreSQL、主控和 Caddy，并显示管理员 `admin` 的随机初始密码。证书签发完成后，在浏览器访问面板的 HTTPS 域名。初次登录后请修改密码、绑定两步验证，并单独保管主密钥和验证器恢复资料。密码修改以数据库为准。

执行以下维护命令前，请先进入部署目录。一键安装使用 `cd /opt/nodeproxy-panel`，手动安装则进入解压后的 `NodeProxy` 目录。

- 重新运行 `sudo bash deploy.sh` 会使用原配置。若首次安装中断，可用 `sudo grep '^NP_ADMIN_PASSWORD=' .env` 查看初始密码。
- `sudo docker compose ps` 查看服务状态，`sudo docker compose logs --tail 100 panel caddy` 检查启动、域名和证书问题。
- 仅运行一个主控实例。不要将数据库、8080 或 Xray 管理端口发布到互联网。建议在边缘代理限制管理页面及 /api/ 的来源，保留节点使用的 /agent、/agent/enroll、/install.sh、/packages/ 和客户使用的 /sub/。
- 主控容器内置前端和两套已编译的节点包。更换包或更新前端后重新构建主控镜像。

## 接入 B、C、D

1. 在「服务器管理」添加一台主机，填写公网 IP、名称、端口区间、分组和备注。建议在首次交付前填入固定的「连接域名」，如 `hk01.example.com`，只填主机名。留空时使用 IP。每台主机单独注册。
2. 选中服务器，点击「安装与迁移命令」，复制并在目标主机执行。需要 curl 和 root 或 sudo 权限。**同一条命令永久有效，可多次复制、重新安装或迁移，直到管理员重置。** 每台服务器的命令独立，请勿在多台机器上同时执行同一条命令。
3. 也可选择「SSH 自动安装」。确保 A 能访问该机器的 SSH 端口。用云厂商控制台核对相应主机公钥的 SHA256 指纹后，输入密码或未加密的 OpenSSH 私钥。支持 root 和具备免密 sudo 权限的账号。凭据仅在安装请求期间使用，不存入数据库。已有主机指纹变化时会拒绝连接。
4. 安装器检查系统、架构、现有服务及 10085 端口，校验安装包摘要，启动两个 systemd 服务。检测到现有 3x-ui 或 Xray 时会退出。不会导入旧客户、覆盖旧服务或自动更改防火墙。已注册的机器可直接重新启动服务。
5. B、C、D 需要能访问 A 的 TCP 443、域名解析服务以及借用站点。只为客户开放实际使用的业务 TCP 端口。云安全组和本机防火墙都需要检查。Agent 通过 WSS 主动连接 A，无需额外开放管理端口。

在节点上排查状态时可执行

```bash
sudo systemctl status nodeproxy-agent nodeproxy-xray
sudo journalctl -u nodeproxy-agent -u nodeproxy-xray -n 80 --no-pager
```

**请像保管管理员密码一样保管安装命令。** 持有者可以接管该机的全部线路。避免将命令留在共享终端历史、日志或工单中，不要发给客户。泄露时立即在「安装与迁移命令」中点击「重置安装命令」，核对当前机器和审计记录。重置会取消尚未完成的申请并作废旧命令，已接入的机器仍使用自己的设备密钥。若已被接管，请用新命令接回可信主机，并更换可能泄露的线路凭据。请保护 `/etc/nodeproxy/agent.env` 和 `/var/lib/nodeproxy-agent`，不要复制设备身份和数据库到另一台机器。

## 更换节点服务器并保持二维码不变

连接域名用于客户链接、二维码、CSV 和订阅。REALITY 借用站点单独设置，默认仍是 `www.apple.com`。在 Cloudflare 将连接域名设为[仅 DNS（灰色云朵）](https://developers.cloudflare.com/dns/proxy-status/)，并把 A 或 AAAA 记录指向当前服务器。「检查 DNS 解析」只核对主控查到的地址是否与填写的公网 IP 一致，无法读取 Cloudflare 后台开关。请检查是否残留指向旧机的其他地址记录。

1. 迁移前确认客户链接已使用固定域名。旧二维码里写死的 IP 无法自动改成域名，可在「编辑资料」补填域名后让客户刷新订阅或重新导入一次。提前降低 [DNS TTL](https://developers.cloudflare.com/dns/manage-dns-records/reference/ttl/)，等原 TTL 过去再切换。
2. 在新机放行原业务端口，执行**原服务器**的永久命令。无需新增服务器或重建节点。主控把原端口、UUID、REALITY 密钥和用量等下发到新机。新机成功加载配置后才接管，端口冲突时原机保持接入，解决冲突后重跑命令。
3. 在面板确认显示「已迁移」，核对新公网 IP、端口和实际客户端连接。默认 Caddy 使用连接来源推断新 IP。经过 NAT、其他反向代理或使用双栈时，若与客户端应连接的地址不符，请在「编辑资料」更正 IP。自建反代应覆盖客户端提交的 `X-Real-IP`。
4. 将**同一连接域名**的 DNS 记录改到新 IP，保持仅 DNS。核对解析后用原二维码实测。只换 IP 并保持域名和线路参数不变时，二维码内容和订阅地址保持不变。
5. 旧机重连不会抢回管理权，但会按缓存继续服务，切换后旧机上的流量不会再汇入主控。待缓存更新、旧连接结束后，在**旧机**运行 `sudo systemctl disable --now nodeproxy-agent.service nodeproxy-xray.service`。DNS 缓存和长连接可能延迟切换。

## 绑定 SOCKS5 落地

1. 在「运营管理 → SOCKS5 落地」选中节点服务器，点「添加落地」。填写名称、公网 IP 或域名和端口。免认证时用户名、密码同时留空，需认证时两项都填。管理员可以维护落地，员工可选择已配置的落地。每台服务器的落地列表独立。
2. 在「节点管理 → 批量创建节点」的「SOCKS5 落地」选择一个出口，整批使用该出口。也可以在创建窗口内添加，保存后会回到原表单并自动选中。默认「服务器直连（不绑定）」。
3. 已有节点可单独「编辑」，或勾选多条后用「批量操作 → 更换落地」切换出口。选「服务器直连」即可解除绑定。只换出口时，端口、凭据、链接、二维码和订阅地址都保留。已有连接可能需要重新连接后才走新出口。
4. 修改落地配置会同步到所有绑定节点。地址、端口和用户名不变时可留空密码保留原值，否则请重新输入。清空用户名和密码可改为免认证。删除前请先解绑所有节点，包括已停用的节点。
5. 节点状态反映 Xray 配置和监听情况，无法保证第三方落地认证成功或网络可用。建议先创建一条并用客户端验证实际公网出口。落地拒绝认证或网络中断时，绑定节点的新请求不会自动改走直连。若使用 IP 白名单，迁移时请提前放行新机。落地域名由节点在创建出站时解析并固定公网地址，变更解析后可重启节点 Xray 重新加载。

主控通过 [Xray gRPC API](https://xtls.github.io/config/api.html) 管理出站和路由。只有绑定的落地凭据会发给对应 Agent，密码不会出现在状态接口、二维码、订阅或 CSV。请使用可信的 [SOCKS5 服务](https://xtls.github.io/config/outbounds/socks.html)，[用户名密码认证协议](https://www.rfc-editor.org/rfc/rfc1929.html#section-3) 本身不加密。请在落地端限制对私网的访问。回退到不支持落地的旧版前，请先解除所有绑定并确认同步完成。

## 批量开通与交付

- 在「节点管理」确认当前机器，再点「批量创建节点」。输入名称前缀、数量和起始端口。单批最多 100 条，默认 10 条，自动顺延并跳过占用端口。服务器端口区间默认为 20000–29999。
- 每条使用独立端口、UUID、X25519 密钥对和 Short ID。默认 VLESS + TCP（RAW）+ REALITY，流控为 xtls-rprx-vision。借用站点留空时使用 www.apple.com，端口 443。域名字段无需填写协议或路径。Agent 从节点所在网络做 DNS、证书及 TLS 1.3 检查。预检确认后会再次核查端口。
- 每条独立记录上行与下行之和。流量单位为 GiB，0 表示不限。有效期按创建时间加整天计算，0 天表示永久。可选 UTC 每月 1 日重置。续费延长未到期节点的截止日，永久或已到期的节点从续费时起算。续费会启用线路，额度耗尽时还需重置流量或提高额度。
- 任务中心记录每条的结果，失败项可筛选后重试。Agent 定期重新核对配置。A 会检查新端口的 TCP 可达性；若仍不可达，检查云安全组、UFW 和端口映射后点击「重新检查公网端口」。TCP 检查不等于完整的 REALITY 握手。
- 面板已移除客户管理和创建节点时的客户关联。旧订阅及其节点关系保留。需要订阅时，在「订阅管理」新建分组，再到节点列表勾选多条，使用「批量操作 → 加入订阅」。勾选当前筛选范围内的节点即可批量复制或导出 CSV。单条可显示二维码。订阅是按分组汇总的 Base64 编码 VLESS 链接列表。重置订阅地址只撤销原订阅入口。已导出的凭据如有泄露，需同时重置 UUID 或密钥并重新交付。
- 备注、链接、二维码和 CSV 可能包含客户资料或访问凭据。请私下交付。员工可管理订阅、查看链接、开通及续期。服务器接入、删除节点、全局财务、备份和员工账号管理限管理员使用。
- 费用以人民币分保存。节点售价是建议价格，续费按实际收款入账。首次开通收款、退款及服务器成本在「财务统计」录入，成本或退款填负数。
- 仪表盘展示离线、核心错误、磁盘高使用率、端口不可达、到期前 7/3/1 天等站内提醒。网页每 5 秒刷新，Agent 通常每 10 秒采样。趋势图每 10 分钟记录一次，按小时汇总正向差值。删除或重置线路可能影响趋势图，不应将图表作为计费凭证。

## 备份、恢复与升级

启动后及每 24 小时生成一次加密备份，可在「系统设置」手动触发。文件位于 A 的 backups/，自动清理超过 7 天的本地备份。异地备份需自行安排。恢复需要原 NP_MASTER_KEY。恢复命令会事务性替换目标数据库内的配置和审计记录，先留存当前备份并停主控。以下文件名需替换为实际备份名。

```bash
sudo docker compose stop panel
sudo docker compose run --rm --no-deps panel restore backups/nodeproxy-时间戳-编号.np
sudo docker compose up -d --wait
```

从旧备份恢复可能重新启用历史账户或撤销后续变更。请核对客户、收款、已撤销凭据和节点状态。节点本地仍会执行缓存的到期和用量策略，重连后接收主控目标配置。主控断线期间新增的远程操作只有在重新连接后才会生效。

主控升级前备份数据库并保留原版本。将新版程序包覆盖到原目录，保留 .env 和 backups/，执行 `sudo bash deploy.sh`。逐台在节点服务器上升级，重启会短暂中断连接。

```bash
sudo bash /opt/nodeproxy/update.sh
# 需要退回上一版时
sudo bash /opt/nodeproxy/update.sh rollback
```

升级脚本从注册的主控获取包并校验摘要。核心配置检查或 systemd 服务启动失败时尝试回退。升级后应从主控确认版本和心跳，再用一条实际链接验收。版本切换通过节点命令行操作。

## 源码、接口与测试

源码包可在具有 Docker Buildx 的 Linux 构建机执行 `bash deploy/build.sh` 生成两套 Linux 二进制和前端资源。直接在源码目录执行 `sudo bash deploy.sh panel.example.com` 时也会在缺少资源时触发构建。编译需下载 Rust、Zig、npm 依赖和锁定版本的官方 Xray 压缩包。内存较小的机器建议用预编译发行包。

本地开发使用 Rust 1.99、Node.js 24 或更高版本和专用 PostgreSQL。前端开发服务器把 /api 和 /sub 转到本机 8080。

```bash
cargo build --locked
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
(cd web && npm ci && npm run build)
export DATABASE_URL='postgresql://用户:密码@127.0.0.1:5432/nodeproxy'
export NP_URL=http://127.0.0.1:8080
export NP_MASTER_KEY=$(openssl rand -hex 32)
export NP_ADMIN_PASSWORD=$(openssl rand -hex 16)
cargo run --locked --bin panel
```

保留 NP_MASTER_KEY 供后续启动使用。开发模式只允许回环地址。发布模式使用 HTTPS。数据库迁移位于 migrations/，Rust 构建时从 proto/ 生成 tonic 客户端，无需手动安装 protoc。

| 入口 | 用途 |
|---|---|
| POST /api/v1/login | 账号、密码及可选动态验证码，返回 HttpOnly 会话 Cookie |
| GET /api/v1/state?server=机器编号 | 主控概览、选定服务器的节点、任务和权限范围内的经营数据 |
| POST /api/v1/action | 通过 op 字段执行 preview、create、edit、enable、disable、renew 等操作 |
| POST /api/v1/logout | 撤销当前会话 |
| GET /sub/令牌 | 按订阅分组读取已同步的有效节点 |
| POST /agent/enroll | 安装器使用永久命令申请接入设备，检查通过后再切换 |
| WSS /agent | 设备认证、配置同步、预检和心跳 |
| GET /health | 主控存活检查 |

管理接口要求 X-NodeProxy 请求头，写入使用 JSON。创建流程先提交 preview，再以相同参数、返回的 ports 和新的 UUID 请求编号 rid 提交 create。单机最近 100 个任务可按 rid 去重。完整调用示例见 tests/smoke.mjs。

集成测试仅使用专用空数据库。准备 Xray-core v26.12.22 可执行文件，设置 XRAY_BIN、TEST_DATABASE_URL、TEST_KEY（64 个十六进制字符）和 TEST_PASSWORD（至少 12 位），执行 `node tests/smoke.mjs`。使用新的 TEST_WORKDIR 可隔离每套环境。可选的 TEST_RESTORE_DB 必须指向另一套可覆盖的测试数据库。测试在本机回环地址启动原机、另一台独立服务器和迁移目标机的 Agent 与核心，另有一个 Xray 客户端。仅在测试配置中允许访问本机回显服务。测试会访问默认借用站点。

## 已知边界

- 发行前在 Windows 上使用真实 PostgreSQL 和 Xray-core 完成了 100 条入站、REALITY 客户端转发、SOCKS5 认证与拒绝直连回退、批量换绑、用量、限额、续费、权限、订阅、重启与恢复测试。迁移测试覆盖端口冲突、100 条链接一致性、用量与订阅保留、旧机重连和安装命令重置。SSH 使用模拟主机验证认证和冲突处理。Linux AMD64/ARM64 已交叉编译，尚未在真实 Linux 主机上验证 Docker、systemd、自动证书、云防火墙或公网接入。先用一台新机器小批试运行。
- 额度检查按采样周期执行，超额和跨重启未采样流量存在误差。停用移除入站、阻止新连接，已有长连接的断开时间取决于核心。在线 IP 是近期活动记录。未提供严格设备数限制或支付级精确计费。
- 当前采用单主控、加密记录和内存缓存。每次同步按服务器保存，尚未完成 100 台服务器同时在线的负载测试、跨主控容灾和独立安全审计。
- 高级出站分流、在线支付、客户登录、代理商、机器人通知和 3x-ui 数据迁移不在本版内。不要直接接管运行中的旧机器。

本项目通过 gRPC 调用 [Xray-core v26.12.22](https://github.com/XTLS/Xray-core/tree/v26.12.22)。随附的 protobuf 文件和 Xray-core 来自该版本，许可证见 [MPL-2.0](proto/LICENSE)。本次 Linux 发行包中的 Xray 二进制由该版本未修改源码使用 Go 1.27.3 构建。协议和接口以 [Xray API 文档](https://xtls.github.io/config/api.html) 及 [REALITY 配置说明](https://xtls.github.io/config/transports/reality.html) 为依据。
