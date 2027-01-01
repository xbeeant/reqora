---
title: 同步与协作
---

# 同步与协作

## 是什么

GPUI 桌面端支持本地 SQLite 工作区与 Git-native 同步；也可登录自托管后端查看协作状态。没有服务端时，本地能力完整可用。

## 在哪里

设置中心分组：

- 协作空间：服务器地址、登录状态与 Git 同步入口。
- 组织：显示当前边界说明（组织创建与邀请管理请用后端 API 或管理控制台）。
- 管理控制台：打开自托管后端 `/admin/` 管理页。

CLI 同步脚本位于 `bin/git-sync.mjs`，Git 镜像入口为 `bin/git-mirror.mjs`。

## 本地 / Git 工作流

1. 把项目数据目录初始化为 Git 仓库或绑定现有仓库。
2. 在修改前拉取远端。
3. 本地调试、保存和执行。
4. 提交并推送工作区快照。
5. 协作者拉取后继续编辑。

常用子命令：

```bash
node bin/git-sync.mjs check
node bin/git-sync.mjs pull
node bin/git-sync.mjs push
node bin/git-sync.mjs sync
node bin/git-sync.mjs status
```

## 云端 / 自托管后端

1. 部署可选 Spring Boot 后端并完成 MySQL 迁移（后端提供 `/admin/` 组织与成员管理控制台）。
2. 桌面端「设置 → 协作空间」填写服务器地址并登录，可查看连接状态。
3. **边界**：GPUI 桌面端暂不提供云端行级同步（Sync Data）、CRDT 自动同步与 Git→Server 转换；多人文件级协作请使用上面的 Git 工作流。

## 冲突处理

外部写入会递增工作区版本并触发检测。可选择刷新保留外部改动，或备份后覆盖。后端行级接口本身按 `updatedAt` 合并（供 API / CLI 调用），但 GPUI 桌面 GUI 当前不执行行级云端同步。

## 边界

- 历史与回滚由本地 SQLite 负责，服务端不保存版本历史。
- 云端 SSE 广播是单机进程内能力；多实例部署需要自行改造。
- 组织创建、邀请与成员管理 GUI 当前不在 GPUI 提供；请通过后端 API 或 `/admin/` 控制台操作。
