import { defineConfig } from "vitepress";

export default defineConfig({
  lang: "zh-CN",
  title: "Reqora 使用文档",
  description: "本地优先、可自托管的多协议 API 工作台使用手册。",
  outDir: "../../../dist-docs",
  cleanUrls: true,
  ignoreDeadLinks: true,
  head: [["link", { rel: "icon", type: "image/svg+xml", href: "/reqora.svg" }]],
  themeConfig: {
    logo: "/reqora.svg",
    siteTitle: "Reqora",
    outline: "deep",
    search: { provider: "local", options: { translations: { button: { buttonText: "搜索文档" } } } },
    socialLinks: [{ icon: "github", link: "https://github.com/xbeeant/reqora" }],
    nav: [
      { text: "指南", link: "/guide/" },
      { text: "协议", link: "/guide/protocols/" },
      { text: "测试", link: "/guide/testing/" },
      { text: "数据", link: "/guide/data/" },
      { text: "运行时", link: "/guide/runtime/" },
      { text: "FAQ", link: "/reference/faq" },
    ],
    sidebar: [
      {
        text: "开始",
        items: [
          { text: "产品概览", link: "/guide/" },
          { text: "安装与快速开始", link: "/guide/installation" },
          { text: "界面导航", link: "/guide/interface" },
        ],
      },
      {
        text: "请求与响应",
        items: [
          { text: "HTTP 与 GraphQL", link: "/guide/protocols/" },
          { text: "WebSocket / SSE", link: "/guide/protocols/websocket-sse" },
          { text: "gRPC / TCP / MQTT / SOAP", link: "/guide/protocols/service-protocols" },
          { text: "鉴权", link: "/guide/protocols/authentication" },
        ],
      },
      {
        text: "回归测试",
        items: [
          { text: "接口文档", link: "/guide/testing/docs" },
          { text: "用例与场景", link: "/guide/testing/cases-scenarios" },
          { text: "套件执行", link: "/guide/testing/suites" },
          { text: "负载测试", link: "/guide/testing/load-testing" },
        ],
      },
      {
        text: "数据与协作",
        items: [
          { text: "变量与模板", link: "/guide/data/variables" },
          { text: "导入导出", link: "/guide/data/import-export" },
          { text: "历史与回收站", link: "/guide/data/history" },
          { text: "同步与协作", link: "/guide/data/sync" },
          { text: "分享与脱敏", link: "/guide/data/sharing" },
        ],
      },
      {
        text: "运行时与平台",
        items: [
          { text: "CLI", link: "/guide/runtime/cli" },
          { text: "MCP 与 AI", link: "/guide/runtime/mcp-ai" },
          { text: "设置与迁移", link: "/guide/runtime/settings" },
          { text: "工作区与项目", link: "/guide/platform/workspaces" },
          { text: "GPUI 与 Web 差异", link: "/guide/platform/gpui-web" },
        ],
      },
      {
        text: "参考",
        items: [
          { text: "快捷键与命令面板", link: "/reference/shortcuts" },
          { text: "常见问题", link: "/reference/faq" },
          { text: "术语表", link: "/reference/glossary" },
          { text: "更新日志", link: "/reference/changelog" },
        ],
      },
    ],
    footer: {
      message: "Reqora 使用文档基于仓库源码编写。",
      copyright: "MIT License",
    },
  },
});
