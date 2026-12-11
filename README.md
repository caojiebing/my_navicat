# DataPilot

适用于 Windows x64 的数据库桌面客户端。0.4.1 支持 MySQL、Microsoft SQL Server 和 PostgreSQL 的连接、对象导航、SQL 查询与联想、表结构、表数据查看与编辑，以及 SQL 和 CSV 导出。

## 使用

- 安装版运行 `artifacts/DataPilot_0.4.1_x64-setup.exe`，内置 WebView2 离线安装程序。
- 便携版解压 `artifacts/DataPilot_0.4.1_x64-portable.zip` 后双击 `DataPilot.exe`。保留同目录的 `DataPilot.portable`，配置将写入 `DataPilot.data`。便携版升级时先退出程序，替换 `DataPilot.exe` 并保留原数据目录。
- 单独复制 `DataPilot.exe` 时，会使用当前 Windows 用户的应用数据目录。便携版需要电脑已有 WebView2 Runtime，缺失时可通过安装版补装。
- 已保存的密码由当前 Windows 用户的凭据管理器保管。复制工作区到其他电脑或用户目录后，需要重新输入密码。
- TLS 默认验证证书和主机名。使用私有 CA 时，可在连接设置中填写 CA 证书路径。
- SQL Server 连接可显式选择「加密并信任服务器证书」。此模式加密传输并跳过服务端身份校验，仅用于已确认可信的服务器。

### 浏览和导出

- 双击表打开数据页，默认每页 1000 行，支持 100、500 和 1000 行以及上一页、下一页。存在主键时按主键排序。长值在网格中预览，导出读取完整值。
- 点击筛选图标可按列匹配文本、空值和非空值。点击列头依次切换升序、降序和默认顺序。筛选与排序作用于整张表，CSV 导出包含所有匹配行。查询页 CSV 导出当前选择的结果预览。
- 右键数据库选择 **导出数据库**，将当前账号可见的用户表结构及数据保存为 UTF-8 SQL 脚本。右键表选择 **导出表结构和数据**，只导出该表。保存位置由系统对话框选择，目标文件需使用新文件名。
- 导出范围以用户表为单位。视图、触发器、存储过程、函数和角色权限留在数据库备份工具中。单表脚本引用其他表时，请先准备所需依赖。MySQL 数据库脚本保留原库名，PostgreSQL 和 SQL Server 脚本在选定的目标数据库中执行。

### 查询和表操作

- 点击 **查询** 或按 `Ctrl+N`，在页内选择连接与数据库。**执行全部** 运行整个编辑器内容。选中内容后按钮变为 **执行选中**，也可以用 `Ctrl+Enter`。**格式化** 按所选连接的 SQL 方言美化语句。
- 输入 `SEL` 可选查询数据、条件查询、统计或 JOIN 模板。`FROM` / `JOIN` 后推荐当前数据库的表和视图，表名或别名加 `.` 后推荐字段。数据库下拉切换后会读取对应库的元数据。用方向键选择，Enter 或 Tab 插入，Esc 关闭。可用灯泡按钮或 `Ctrl+Space` 手动打开联想。
- 每次执行使用所选数据库的新会话。临时表和未完成事务在本次脚本范围内使用。每个结果集最多预览 1000 行，脚本会继续处理后续语句和结果集。
- **导入** 将 UTF-8 或带 BOM 的 UTF-16 SQL 文件载入查询页，检查目标库与脚本后手动执行。文件上限为 8 MiB。
- **备份** 导出所选数据库的用户表结构和数据为 SQL 文件。**导出** 使用当前对象或提示选择数据库。
- 右键表可查看字段定义和主键。单击行号选择记录，点击垃圾桶并确认后按主键删除。无主键、主键无法完整定位记录或不支持事务的表限制删除。
- 点新增或编辑图标打开记录表单。新增时每列可选数据库默认值、输入值或 NULL。编辑使用原主键及修改字段的原值定位，发现变更时请刷新后重试。自动生成列、二进制列及截断值等可在 SQL 查询页处理。
- 查询页支持 `Ctrl+S` 另存 SQL。在时钟图标处可搜索本次会话最近执行的语句并重新打开。表结构页可查看、复制建表 SQL。右键表可生成预览 SELECT 或收藏，收藏入口位于「查看 → 表收藏」。

## 开发

开发环境需要 Node.js、Rust 的 Windows MSVC 工具链、Microsoft C++ 工具及 WebView2 Runtime。

```powershell
npm ci
npm run desktop:dev
npm run desktop:build
./scripts/package-portable.ps1
```

标准构建会将安装包放在 `src-tauri/target/release/bundle/nsis/`。便携打包脚本默认写入 `artifacts/`。

- [项目进度](docs/ROADMAP.md)
- [工程架构](docs/ARCHITECTURE.md)
- [设计规范](docs/UI_SPEC.md)
- [兼容矩阵](docs/DATABASE_COMPATIBILITY.md)
- [验证报告](docs/TEST_REPORT.md)
- [隔离数据库验收](tests/database/README.md)
