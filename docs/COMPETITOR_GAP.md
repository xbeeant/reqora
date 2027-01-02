# Reqora vs Postman / Apifox 免费能力差距审计

> 审计基线：`f2d4d95`（master，2027-01-02），并计入本轮工作树中的实现。
> 范围：Postman / Apifox 的免费或非商用能力；SSO、RBAC、组织计费、审计、云端团队空间、私有化管理后台与企业配额不纳入补齐范围。
> 证据口径：只把 Rust 引擎、共享 TS 逻辑、GPUI 界面、CLI/MCP 入口或自动化测试中可验证的行为记为“已具备”；产品文档单独声明不计入。

## 判定标准

| 等级 | 含义 | 处理原则 |
| --- | --- | --- |
| P0 | 免费版基础高频能力；缺失会直接阻断常见 API 调试/回归工作流 | 本轮最优先 |
| P1 | 重要但通常可通过替代路径绕过，或集中在特定协议/团队流程 | 本轮在 P0 之后择优落地 |
| P2 | 锦上添花、小众协议或生态扩展 | 后续迭代 |
| 非商用不补 | 属于组织/企业采购能力，明显超出个人与本地团队免费工作流 | 只登记，不实现 |

工作量：S（约 0.5–1 人日）、M（约 2–4 人日）、L（约 1 周以上）。

本轮实际落地的四项是：**P0 统一变量作用域**、**文件夹级 auth / 脚本配置**、**Cookie 加密跨重启持久化** 与 **CLI run-collection**。第三批在此之上补齐 OpenAPI 设计器、GPUI securityScheme 映射、MQTT over WebSocket、NTLM/NTLMv2 与 PKCS#12 客户端证书。

## 一、请求与调试

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状（代码/测试/界面） | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| 标准 HTTP 方法编辑 | GET/POST/PUT/PATCH/DELETE/HEAD/OPTIONS，并允许自定义方法 | **本轮补齐（P2 批次）**：Rust `http::parse_method` 放开 RFC 9110 token 校验（1–32 位 tchar，自动大写，拒绝控制字符/空格/分隔符），支持 PROPFIND/MKCOL/REPORT/TRACE 等；GPUI 下拉提供标准 + WebDAV 扩展方法及「自定义方法…」输入弹窗（非法 token 留在弹窗内报错）；Postman/cURL/Insomnia/HAR 导入与快照归一化保留自定义方法 | 本轮关闭 P2 | —
| URL、Query、Header、路径参数 | 统一表格、启停、变量替换 | `RequestSpec`、`editor.rs`、`template.rs` 与 HTTP 集成测试均覆盖 | 已对齐 | — |
| JSON/Raw/表单/文件/二进制/GraphQL Body | 全部常用 Body 类型 | `BodySpec` 七种形态；多部件文件、GQL variables 有 Rust 集成测试 | 已对齐 | — |
| 请求级超时、重定向、TLS、Cookie、代理、HTTP 版本 | 请求与全局均可覆盖 | GPUI 请求设置页覆盖；`http.rs` 直连执行并测 HTTP/1.1/2/3 参数 | 已对齐 | — |
| Cookie 自动捕获与会话共享 | 域/路径/Secure/过期规则；跨请求共享 | `cookies.rs` 实现 RFC 6265 匹配，重定向链共享；19 个单测 | 已对齐 | — |
| Cookie 管理器手动增删改 | 可视化查看、编辑、删除、清空 | **本轮补齐**：`CookieStore::upsert/remove`、GPUI Cookie 管理器、校验非法名称/路径/控制字符 | 本轮关闭 P1 | — |
| Cookie 跨重启持久化 | 桌面客户端退出后仍保留 | **本轮补齐**：Cookie 罐序列化后经项目 Vault AES-GCM 加密写入 `workspace.db`；重启恢复、过期清理、手动/捕获/重定向共用同一 store | 本轮关闭 P1 | — |
| HTTP(S) 代理 | 支持 HTTP/HTTPS 代理；SOCKS 视客户端版本 | `reqwest::Proxy::all` + 全局/请求覆盖；显式拒绝非法 URL | 已对齐 | — |
| SOCKS 代理 | 免费版可配置 SOCKS5 | **本轮补齐（P2 批次）**：workspace reqwest 启用 `socks` feature；`parse_proxy_url` 校验 http/https/socks4/socks4a/socks5/socks5h，非法协议或缺主机给出中文错误；SOCKS 连接失败/超时时按 socks5（本地 DNS）与 socks5h（远端 DNS）给出排查提示；GPUI 全局设置与请求设置页说明 socks5/socks5h 差异并在保存前校验；含本地 SOCKS5 握手隧道与不可达代理测试 | 本轮关闭 P2 | —
| TLS 验签开关与自签证书调试 | 支持关闭验签 | `verify_tls` 贯穿请求规格、客户端和设置页 | 已对齐 | — |
| 客户端证书 mTLS（PEM） | 支持证书/私钥/CA | `AuthSpec::Mtls`、请求编辑器、PEM 校验与 PEM 拼接测试 | 已对齐 | — |
| PKCS#12 / PFX 客户端证书 | Postman 可导入 PFX | **本轮补齐（第三批）**：`pkcs12.rs` 纯 Rust 解析 PFX（PBES2 AES-256/3DES、SHA-1 PBE 3DES、legacy RC2/RC4、无加密 keyBag、SHA-1/256/384/512 MAC 校验、`localKeyId` 匹配证书并提取 CA）；解密为 PKCS#8 PEM 送入现有 mTLS/rustls 路径；GPUI 支持 .p12/.pfx 选文件、口令输入、一键校验与非泄密错误提示；5 组 OpenSSL fixture + 本地双向 TLS 握手测试 | 本轮关闭 P1 | — |
| Basic / Bearer / API Key | 全支持 | Rust/TS 归一化、请求头/查询参数注入、导入导出与安全摘要均覆盖 | 已对齐 | — |
| Digest 认证 | 支持 MD5/SHA-256 挑战响应 | **本轮补齐**：Rust 读取 401 `WWW-Authenticate` 后重试；MD5/SHA-256/SHA-512-256、`-sess`、qop=auth；RFC 7616 向量 + 本地 401 集成测试；GPUI 编辑器与 Postman/OpenAPI 映射 | 本轮关闭 P1 | — |
| NTLM | Postman 免费版支持 NTLM/NTLMv2 | **本轮补齐（第三批）**：`ntlm.rs` 实现 NEGOTIATE/CHALLENGE/AUTHENTICATE、NTLMv2 hash/blob 与 Type 3；HTTP 401 自动挑战重试；GPUI 编辑、Postman/OpenAPI 映射；RFC/已知向量与本地 mock HTTP 集成测试 | 本轮关闭 P1 | — |
| Hawk / OAuth 1.0 | Postman 提供；使用面较窄 | 未实现 | P2 | M |
| OAuth 2.0 | 授权码/PKCE、客户端凭证、密码、隐式；可管理 token | Reqora 四种 grant、PKCE S256、token 刷新/持久字段、GPUI 授权操作与 Rust token 请求均有测试 | 已对齐 | — |
| OAuth 2.0 Device Flow / 浏览器回调增强 | Postman/Apifox 提供常见 IdP 流程 | **本轮补齐（P2 批次）**：`auth.rs` 新增 `request_device_authorization` / `poll_device_token`（RFC 8628 `urn:ietf:params:oauth:grant-type:device_code`，处理 `authorization_pending`、`slow_down` 退避、`access_denied`、`expired_token`、超时与取消）及 `parse_callback_url`（完整 URL/query/fragment、state CSRF 校验、error 描述）与回环回调监听 `listen_loopback_callback`；GPUI OAuth2 面板新增「设备流」grant、设备验证码/验证链接展示、后台轮询与取消按钮，浏览器回调支持一键启动本地监听自动换 token，也支持粘贴完整回调 URL/fragment 换 token | 本轮关闭 P2 | —
| AWS SigV4 | Header 签名、查询预签名、session token | `auth.rs` + TS 镜像 + CLI/GPUI 编辑器；RFC/已知向量和双向实现测试 | 已对齐 | — |

## 二、变量、脚本与测试

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状 | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| 环境变量 | 命名环境、当前环境切换、导入导出 | `Environment`、环境管理器、私有值、环境对比/合并与 CLI 变量表 | 已对齐 | — |
| 动态变量 | 时间、随机数、UUID、姓名/地址/网络等 | `dynamic.ts` 与 Rust `dynamic.rs` 覆盖大量变量，并有双实现 golden 测试 | 已对齐 | — |
| 全局变量 | Postman globals；Apifox 全局变量/目录 | **本轮补齐**：快照 `globals`、存储行模型、CLI 请求链与 GPUI 变量来源全部支持 | 本轮关闭 P0 | — |
| 集合/文件夹/本地作用域变量 | global < collection < folder < environment < local 的继承与覆盖 | **本轮补齐**：`variableScopes.ts` + GPUI `scoped_variables`，按 local > data > environment > collection > folder > global 解析；Postman 集合/分组变量导入导出贯通 | 本轮关闭 P0 | — |
| 变量自动补全 | 全作用域可见、来源提示 | **本轮补齐**：TS/GPUI 补全覆盖全部作用域，显示来源并隐藏私密值 | 本轮关闭 P1 | — |
| Pre-request 脚本 | JS 沙箱、请求改写、变量 API | `scripts.ts`、GPUI 脚本编辑器、CLI `node:vm` 超时沙箱 | 已对齐 | — |
| Post-response 脚本与测试 | JS 测试、断言、变量提取 | `test/assert/assertVar/log` 类 API、脚本结果和错误隔离 | 已对齐 | — |
| 断言模型 | 状态码、JSONPath、Header、耗时等 | 声明式断言与脚本测试并存；响应示例可生成断言 | 已对齐 | — |
| 集合级脚本/鉴权 | 集合与文件夹均可配置 | **本轮补齐**：集合与文件夹 `auth` / `preScript` / `postScript` 可配置；CLI 按根 → 子文件夹 → 请求合并 pre，反向合并 post | 本轮关闭 P1 | — |
| 文件夹级脚本/鉴权覆盖 | Postman/Apifox 常用分组能力 | **本轮补齐**：GPUI 文件夹「配置」入口、`set-folder-config`、inherit 覆盖与父子链继承测试 | 本轮关闭 P1 | — |
| 脚本第三方模块生态 | Postman sandbox 包库较丰富 | **本轮补齐基础层（P2 批次）**：共享 `WORKER_HELPERS_SOURCE`（桌面 Worker 与 CLI `node:vm` 同一份）内置白名单纯函数模块——`lodash`/`_`（get/set/unset/pick/omit/groupBy/keyBy/sortBy/orderBy/uniq/uniqBy/chunk/flatten/compact/difference/intersection/merge/cloneDeep/isEqual/map/filter/find/includes/sumBy/camelCase/escape 等，防 `__proto__` 污染）、`crypto`/`crypto-js`（纯 JS 同步 MD5/SHA1/SHA256 与 HMAC + randomBytes + WebCrypto subtle）、`cheerio` 与 XML 解析器（纯 JS 标签/属性/实体解析，支持标签、`.class`、`#id`、属性值比较、后代与 `>` 子选择器、逗号分组及 `.text()/.html()/.attr()/.each()/.find()/.filter()/.children()`）；支持 `require("lodash"/"cheerio"/"crypto"/"crypto-js"/"xml")` 白名单加载，显式拒绝 `fs`/`child_process`/`path`/任意 npm 包；同时补齐 Postman `pm.*` 核心兼容（`pm.test`、`pm.expect` Chai 风格链式断言、`pm.response.code/reason/responseTime/text()/json()/header()/to.have.status/to.be.ok()`、`pm.environment`/`pm.globals`/`pm.collectionVariables`/`pm.variables`/`pm.iterationData` 及 `pm.request`）；任意第三方 npm 包仍属 L 级超范围，不在本轮落地 | 部分关闭（内置纯函数模块与 `pm.*` 基础层本轮关闭 P2） | — |
| 用例、场景、套件 | 支持用例/流程回归 | `ApiCase`、`TestScenario`、`TestSuite` 与条件/循环/提取/历史均有实现 | 已对齐 | — |
| 数据驱动运行（CSV/JSON） | Collection Runner 可加载数据文件迭代 | `scenario.ts`（CSV 解析/序列化）、`scenarioRunner.ts`（多轮 dataset 执行）、`collectionRunner.ts`；dataset 单测与 CLI 报告每行结果 | 已对齐 | — |
| 批量收集运行 | Postman Collection Runner | 本地集合执行器、CLI run-suite/scenario/case 已覆盖 | 已对齐 | — |

## 三、响应查看与效率工具

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状 | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| 响应 Pretty/Tree/Raw 与搜索 | 文本/JSON 高亮、查找、折叠 | `response.rs`、虚拟响应体、JSON 搜索/参数树/大响应分页 | 已对齐 | — |
| Headers / Cookie / 耗时 / 大小 | 全量查看 | Response 11 个标签、Set-Cookie 与阶段计时；大响应落盘 | 已对齐 | — |
| 原始请求/响应 | 可检查报文 | `wire_request` / `wire_response` 重构并展示，非网络抓包但有测试约束 | 已对齐 | — |
| 保存响应示例 | 保存为 Example 并供文档/Mock 使用 | `ResponseExample`、保存去重、文档/Mock 绑定 | 已对齐 | — |
| 响应对比 | 两次响应/Baseline 对比 | `diff.rs`、`responseDiff.ts`，文本行 diff + JSON 字段 diff | 已对齐 | — |
| 代码生成 | Postman 20+ 语言/框架 | **本轮补齐（P2 批次）**：22 个内置目标（原 10 个 + cURL Unix/Windows、TypeScript fetch、jQuery、XHR、Python httpx、Go Resty、PHP Guzzle、Java HttpClient、Kotlin OkHttp、Swift URLSession、Rust reqwest）+ 自定义模板；TS 与 GPUI Rust 同步实现；扩展鉴权（OAuth2/SigV4/mTLS/Digest/NTLM）只输出占位注释，GPUI 代码页对 `secret: true` 变量保留 `{{变量名}}` 占位不展开真实密钥 | 本轮关闭 P2（语言广度） | —
| 代码生成密钥安全 | 可生成真实值或变量 | 生成器不写入 OAuth2/SigV4/mTLS/Digest 密钥，只输出占位提示 | 已对齐 | — |
| 命令面板/全局搜索/快捷键 | Postman 命令面板；Apifox 快捷搜索 | `globalShortcuts.ts`、`searchQuery.ts`、GPUI 全局搜索与快捷键文档 | 已对齐 | — |
| 历史、过滤和重放 | 请求历史与搜索 | 独立加密 SQLite 执行历史、分页摘要、响应快照与重放 | 已对齐 | — |
| 修订历史 | Postman 保存版本；Apifox 修订 | `RequestRevision`、每接口上限、修订 diff/恢复 | 已对齐 | — |

## 四、协议能力

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状 | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| HTTP/HTTPS | 核心能力 | `reqora-core/src/service/http.rs`，桌面/CLI/MCP 共用 | 已对齐 | — |
| GraphQL over HTTP | 查询、变量、schema 辅助 | GraphQL Body、variables 校验、内省/schema 工具与导入导出 | 已对齐 | — |
| GraphQL Subscription | 通过 WebSocket/SSE 订阅 | **本轮补齐（P2 批次）**：`graphql_subscription.rs` 实现 `graphql-transport-ws`（connection_init/ack、subscribe、complete、ping/pong、错误帧）与 SSE（`SseParser` 解帧、`complete` 事件停止）双通道；增量 `data` 深度合并与最近 50 条时间线快照；GPUI GraphQL 编辑器底部新增一键「WS 订阅 / SSE 订阅 / 停止订阅」面板，展示连接状态、消息数、合并 JSON 与倒序时间线，后台 tokio 运行支持取消与断开；含本地 mock WS 握手（含子协议校验）与 SSE HTTP 流端到端测试 | 本轮关闭 P2 | — |
| SSE | 流式帧、事件解析、重连/停止 | `sse.rs`、GPUI SSE 时间线、取消与落盘测试 | 已对齐 | — |
| WebSocket | 建连、收发、时间线、Header/鉴权 | `service/ws.rs`、GPUI 协议面板、会话与事件测试 | 已对齐 | — |
| gRPC | Unary/流式、proto/反射、TLS | `service/grpc.rs` 编译/反射/调用/流、GPUI 面板和测试 | 已对齐 | — |
| MQTT TCP/TLS | 发布/订阅/QoS | `service/mqtt.rs` + GPUI 面板；测试覆盖 TCP/TLS 与限制 | 已对齐 | — |
| MQTT over WebSocket | Postman/Apifox 可经 WS 连接 broker | **本轮补齐（第三批）**：`mqtt.rs` 支持 `mqtt(s)` 与 `ws(s)` URL/scheme、默认端口与 path；WebSocket 以 `mqtt` 子协议建连并适配为 MQTT 字节流，保留原 TCP/TLS 会话循环；GPUI 面板可填完整 URL 或 WebSocket path；本地 mock broker 验证 CONNECT/SUBSCRIBE/PUBLISH/DISCONNECT 与事件 | 本轮关闭 P1 | — |
| SOAP | XML envelope、Header、WSDL 辅助 | HTTP 上的 SOAP 投影、SOAPAction、WS-Security 与模板 | 部分对齐（无 WSDL 浏览器） | P2 | M |
| 原始 TCP | Postman 无内置；Apifox 亦非核心 | `service/tcp.rs` 与 GPUI TCP 调试 | 超出对标 | — |
| Socket.IO / Kafka | 并非免费核心 HTTP 能力 | 不支持；README 明确记录；本次 P2 批次按任务要求明确保留不做（小众协议、L 级且非核心免费对标），保留后续单独评估 | P2（本次保留不做） | L |

## 五、集合、Mock、设计、文档和迁移

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状 | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| 集合、文件夹、树形管理 | 原生集合/文件夹 | `collections/items/folder`、空文件夹、拖拽/树工具与测试 | 已对齐 | — |
| 集合级鉴权继承 | 支持 | `collection_auth_for_draft`、`resolveAuth`、多入口继承测试 | 已对齐 | — |
| 本地 Mock 服务 | Postman Mock Server 有云端配额；Apifox 本地/云端 | 本地 Axum Mock、响应示例、JSON Schema 生成、条件/Header/延时与日志 | 已对齐（云端非范围） | — |
| Mock 条件路由 | 按 query/header/body/cookie 匹配 | `mock.rs` 规则模型、GPUI 编辑与 mock header/log 测试 | 已对齐 | — |
| Postman 导入/导出 | Collection v2.0/2.1、环境 | `transfer/postman.ts` + GPUI `transfer.rs`；变量、auth、body、folder 与往返测试 | 已对齐 | — |
| OpenAPI/Swagger 导入/导出 | 3.0/3.1 常用子集、security scheme 往返 | 共享 TS/CLI 主链支持 JSON/YAML、servers/security/schema/example 并含 Digest；GPUI Rust 路径覆盖 paths/schema/example，但导入不映射 security、导出不生成 securitySchemes | P1（GPUI 缺口） | M |
| cURL / HTTPie / Hurl | 导入、代码生成/运行 | 三种导入器、curl 代码生成、Node/Rust CLI 传输 | 已对齐 | — |
| HAR / Insomnia / Bruno / HTTP 文件 / YAML | 多格式迁移 | `transfer/{har,insomnia,bruno,httpFile,yaml}.ts`、GPUI 导入；有各自单测 | 已对齐 | — |
| ZIP / 多 workspace 打包导入 | Postman/Apifox 可导入导出包 | **本轮补齐（P2 批次）**：新增 `zip_package.rs`（纯 Rust store/deflate ZIP 读写，支持 Zip64/多卷/加密/符号链接拒绝）；防 zip-slip（拒绝 `..`、绝对路径、反斜杠逃逸、盘符、NUL）、防解压炸弹（条目数 512、单文件 16MiB、总解压 64MiB、压缩比 200:1 上限、CRC32 校验）；导入 ZIP 或多选文件时按顶层目录识别多 workspace 并保留集合结构新建集合、合并环境；GPUI 导入/导出弹窗新增「ZIP / 多文件 / 多 workspace 导入」与「导出 ZIP 工作区包」入口（导出逐集合 Postman v2.1 + 环境 + `reqora-pack.json` 并脱敏密钥） | 本轮关闭 P2 | — |
| OpenAPI 规范可视化设计器 | Apifox 核心：接口定义即文档并可整体编辑/校验 | **本轮补齐（第三批）**：GPUI「OpenAPI」设计器提供 info/servers/security/paths/components schemas 文档树与侧栏导航；operation/schema 增删改、info/servers 编辑；`openapi_designer.rs` lint（info/path/server 必填、operationId 重复、无 summary、path 参数 required、缺失 $ref 与 securityScheme 引用）；直接写回现有 `collections[].items` / `dataModels`（不另建请求真相源），`openapiSpec` 元数据持久化到项目 SQLite `meta`；支持 3.0.3/3.1.0 脱敏导出与导入回写 | 本轮关闭 P1 | — |
| 数据模型 / JSON Schema | Apifox 数据模型 | `DataModel`、引用、请求/响应绑定、Mock 派生与校验测试 | 已对齐 | — |
| Markdown/HTML 文档站 | 生成、浏览、搜索、代码样例 | `collectionDoc.ts`、`docSitePayload.ts`、本地 HTML/Markdown、章节与错误码 | 已对齐 | — |
| 公开文档发布 | Postman 公开 Workspace；Apifox 分享文档 | Reqora 有本地导出与可选自托管发布记录；公开 Web 工作台已按 owner 决策删除 | 非商用不补（云端托管） | — |
| SDK/接口代码示例 | Apifox 自动生成多语言 SDK | Reqora TypeScript/Python SDK 导出及响应代码生成 | 部分对齐 | P2（语言覆盖） |

## 六、自动化、持久化与 AI

| 能力项 | Postman / Apifox 免费版表现 | Reqora 现状 | 差距等级 | 工作量 |
| --- | --- | --- | --- | --- |
| 命令行运行器 | Newman / Apifox CLI | `bin/reqora.mjs` run-case/scenario/suite，证据、JUnit、JSON 报告 | 已对齐（本地工作区） | — |
| 直接运行导入的 collection 文件 | `newman run collection.json` 无需先建工作区 | **本轮补齐**：`reqora run-collection <file>` 解析 Postman/OpenAPI 后用真实传输运行，不写工作区，支持 folder、delay、stop-on-failure 与 JSON/JUnit 报告 | 本轮关闭 P1 | — |
| CI 门禁与证据 | CLI 失败码、JUnit/JSON、报告 | `reqora.run.v1`、JUnit/JSON、evidence gate、CI 单测 | 已对齐 | — |
| 负载/基准测试 | Postman Collection Runner 可迭代；专用压测多在商业/外部工具 | `bench.rs`、`loadtest.mjs`、并发延迟分位/吞吐与 GPUI 面板 | 已对齐 | — |
| 本地持久化 | 桌面本地数据与导出 | 每项目 SQLite、快照恢复、64 MiB 可配置上限、行级 Git 同步 | 已对齐 | — |
| 凭据保险库与隐私 | Postman Vault 部分能力属付费；Apifox 本地凭据 | AES-256-GCM、OS Keychain、私密变量、统一脱敏、静态加密测试 | 已对齐 | — |
| 备份/恢复 | 导出集合/环境 | **本轮补齐（P2 批次）**：新增 `backup.rs` 整库加密备份与轮转——PBKDF2-HMAC-SHA256（200k 迭代随机盐）派生密钥 + AES-256-GCM 加密整份 SQLite 一致性快照（在线备份 API 读取），输出 `.rkb` 二进制备份（非明文，口令/篡改无法解密）；按保留份数（默认 10）自动轮转删除最旧备份且不动无关文件；GPUI 设置中心「项目」面板新增「整库加密备份与轮转」卡片（密码/保留数输入、立即加密备份、恢复备份、最近备份列表）；恢复前强制 GCM 认证 + `PRAGMA integrity_check` 并备份当前库后原子替换重载；含错误密码/篡改密文拒绝、轮转保留数与恢复后数据校验测试 | 本轮关闭 P2 | — |
| AI 自然语言生成请求 | 免费额度、不同厂商 | OpenAI 兼容端点 + 草稿确认流；AI 计划/工具页 | 已对齐 | — |
| AI 读取/执行/诊断 API | Postman AI Agent 商业功能为主 | 26 个 MCP 工具，读默认、写需显式 allow-write、敏感值脱敏 | 已对齐（本地 MCP） | — |
| AI 失败修复/自动测试生成 | Postman/Apifox AI 提供生成用例 | Reqora 可生成请求并按示例生成断言，但无多轮失败归因后的自动修复工作流 | P2 | M |
| 版本/修订/同步 | 云端版本或 Git | 本地修订 + Git-native 文件同步；不做行级云同步 GUI | 已对齐（本地） | — |

## 七、非商用能力（只登记，不实现）

| 能力项 | Postman / Apifox 商业表现 | Reqora 决策 |
| --- | --- | --- |
| SSO / SAML / SCIM | 企业身份与自动开通 | 非商用不补 |
| RBAC、成员角色、项目权限 | 组织级细粒度授权 | 非商用不补 |
| 团队计费、席位、配额、账单 | SaaS 组织治理 | 非商用不补 |
| 审计日志与合规导出 | 企业安全审计 | 非商用不补 |
| 云端团队协作空间/实时评论 | 托管团队资产 | 非商用不补；Reqora 保留本地/Git 协作 |
| 私有化部署管理后台 | 企业部署运维 | 非商用不补；可选自托管服务不等于企业管理后台 |
| 企业 API 治理、强制规范与集中策略 | Postman Governance 等 | 非商用不补 |
| 组织级监控告警与大规模调度 | 企业运营 SLA | 非商用不补；个人可由 CI/cron 调 CLI |
| 企业级私有包/密钥分发中心 | 组织基础设施 | 非商用不补 |

## 八、本轮结论

### 已关闭

- **Digest 认证（P1）**：从“不支持”变为可自动处理 401 挑战的完整 HTTP Digest 客户端；覆盖 RFC 7616 常用算法、`qop=auth`、变量替换、GPUI 编辑、Postman/OpenAPI 迁移和 Node 降级诊断。
- **Cookie 手动管理（P1）**：在自动 Cookie Jar 之上增加手动新增/覆盖/删除、域名/路径规范化、Host-only/Secure 标记及注入防护。
- **统一变量作用域（P0）**：global/folder/collection/environment/data/local 在 TS 与 GPUI 中使用一致优先级；变量补全与导入导出、CLI 执行链同步覆盖。
- **文件夹级 auth / pre-request / post-response 脚本（P1）**：`folderConfigs` 支持父子覆盖、inherit 回退、CLI 脚本链与 GPUI 配置弹窗。
- **Cookie 跨重启持久化（P1）**：Cookie 以 AES-GCM 信封存入项目 SQLite，重启恢复并在每次发送后清理过期项。
- **CLI run-collection（P1）**：一次性导入并执行 Postman/OpenAPI collection 文件，复用 collection runner、证据与报告格式。
- **OpenAPI 设计器（P1，第三批）**：GPUI 规范树、operation/schema 增删改、必填与基本 lint、双向同步现有请求/模型，并支持 3.0.3/3.1.0 导出。
- **OpenAPI securityScheme（P1，第三批）**：导入映射到 Reqora 鉴权，operation/全局 security 覆盖；导出生成 securitySchemes 与 operation.security。
- **MQTT over WebSocket（P1，第三批）**：支持 `ws(s)` 子协议建连，保留 TCP/TLS 会话行为，并有 mock broker 集成测试。
- **NTLM/NTLMv2（P1，第三批）**：客户端协商与 401 挑战重试、GPUI 编辑、Postman/OpenAPI 映射，覆盖已知向量与本地 mock HTTP。
- **PKCS#12 / PFX 客户端证书（P1，第三批）**：PFX 解密与 PEM 转换、mTLS 握手验证、GPUI 文件选择与口令错误提示。
- **自定义 HTTP 方法（P2）**：RFC 9110 token 校验替代固定 7 方法白名单；GPUI 下拉含常见扩展方法与自定义输入弹窗，导入/快照归一化同步放开。
- **SOCKS 代理（P2）**：reqwest 开启 socks，支持 socks5://（本地 DNS）与 socks5h://（代理侧 DNS）及 http/https/socks4，GPUI 设置页提示与保存校验、SOCKS 专用错误提示。
- **OAuth 2.0 Device Flow / 浏览器回调增强（P2）**：RFC 8628 设备码轮询（pending / slow_down / access_denied / expired_token / 取消）、GPUI 验证码与验证链接展示、回环回调自动监听换 token、回调 URL state 校验与 fragment token 解析。
- **代码生成语言广度（P2）**：从 10 个扩展至 22 个目标，TS 与 GPUI Rust 双端一致；密钥脱敏覆盖扩展鉴权占位与 `secret` 变量不展开。
- **GraphQL Subscription（P2）**：一键从 GraphQL 草稿切换至 WS `graphql-transport-ws` 或 SSE 订阅，深度合并增量数据、维护时间线并支持手动停止与服务端 complete。
- **ZIP / 多 workspace 打包导入导出（P2）**：安全 ZIP 读写与防 zip-slip/解压炸弹；支持 ZIP 包或多选文件导入并按目录保留多 workspace 集合结构，GPUI 可一键导出含多集合/环境的 ZIP 包（脱敏）。
- **一键整库加密备份与轮转（P2）**：PBKDF2 + AES-256-GCM 加密整库 `.rkb` 备份，按保留数轮转清理旧备份；GPUI 设置页支持备份/恢复入口，恢复前强校验密码、认证标签与 SQLite 完整性。
- **脚本内置模块与 `pm.*` 兼容基础（P2，部分关闭）**：白名单纯函数 `lodash`/`crypto`/`crypto-js`/`cheerio`/XML 解析与 `pm.*` 核心 API 进入共享 `WORKER_HELPERS_SOURCE`；外部 npm 包与非白名单原生模块明确拒绝。

> 本次明确保留不做：`Socket.IO` / `Kafka`（小众协议 P2 L 级，非核心免费对标）；AI 失败修复 / 自动测试生成（需真实 AI 端点与模型效果评估，无确定性离线验收口径）。

### 仍优先建议

1. 后续按竞品演进复核 P2 非核心协议与平台专属增强；第三批 P1 清单已全部关闭。

## 审计证据索引

- 请求发送、Proxy/TLS/重定向/HTTP 版本、客户端证书（PEM/P12）、Cookie、Digest、NTLM：`src-tauri/crates/reqora-core/src/service/{http,auth,pkcs12,cookies,ntlm}.rs` 及相邻测试。
- GPUI 编辑与响应界面：`src-tauri/crates/reqora-gpui/src/ui/{editor,editor_subtabs,response,protocols}.rs`。
- CLI/MCP 执行与诊断：`bin/{requester,reqora,mcpServer}.mjs`。
- 变量、脚本、断言、数据驱动：`src/lib/{template,dynamic,scripts,collectionRunner,collectionScripts,scenarioRunner}.ts`、`src/lib/assertionFromExample.ts`；对应 `test/`。
- 导入导出与代码生成：`src/lib/transfer/*`、`src/lib/exportFormats.ts`、`src/lib/codegen.ts`、`src-tauri/crates/reqora-gpui/src/transfer.rs`。
- 本地存储、历史和保险库：`src-tauri/src/{storage,service/history,service/vault,projects}.rs`。
- 协议服务：`src-tauri/src/service/{ws,grpc,mqtt,tcp}.rs`、`src-tauri/crates/reqora-core/src/service/{sse,mock}.rs`。
