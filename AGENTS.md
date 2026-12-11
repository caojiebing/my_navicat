# DataPilot 项目约定

DataPilot 是面向开发人员和数据库管理员的 Windows x64 数据库桌面客户端。当前支持 MySQL、SQL Server 和 PostgreSQL。

- 先阅读需求、现有实现和 `docs/ROADMAP.md`。按阶段推进，优先局部改动并复用既有组件。
- Vue 采用 TypeScript、Composition API 和 `script setup`。Tauri IPC 负责系统入口，数据库方言和驱动代码集中在 Rust。
- 界面采用紧凑的桌面布局、统一图标和弹窗。检查键盘交互、浅深色主题、侧栏与工作区布局。
- 保持现有 API 兼容。凭据使用 Windows Credential Manager，普通 SQL 参数化，TLS 默认校验身份。
- 测试使用隔离环境。外部数据库凭据及可能丢失数据的操作须先向用户确认。
- 修改后运行测试和构建，更新进度、兼容矩阵与测试报告。完成时列出文件、关键 diff、验证结果和风险。
- 未经授权不创建分支、不提交、不推送。获授权提交时遵循 Conventional Commits。
