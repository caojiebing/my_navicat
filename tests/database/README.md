# 隔离数据库验收

使用 Docker Compose 启动独立测试实例。端口仅发布到回环地址。设置三个仅用于本次测试的密码及一个 MySQL root 密码，再从项目根目录执行以下命令。SQL Server 密码需要符合其复杂度要求。

```powershell
./tests/database/create-certs.ps1
docker compose -f tests/database/compose.yaml up -d --wait
docker compose -f tests/database/compose.yaml exec -T sqlserver bash -ec 'SQLCMDPASSWORD="$MSSQL_SA_PASSWORD" /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -C -b -f 65001 -i /tmp/seed.sql'
$env:PILOT_MSSQL_USER = 'sa'
$env:PILOT_MSSQL_TLS = 'verify'
$env:PILOT_MSSQL_CA_CERT = (Resolve-Path '.test-runtime/compose-certs/ca.pem').Path
cargo test --manifest-path src-tauri/Cargo.toml live_ -- --include-ignored
```

Compose 和测试共用以下进程级环境变量。

| 环境变量 | 含义 |
| --- | --- |
| `PILOT_MYSQL_ROOT_PASSWORD` | MySQL 镜像初始化密码 |
| `PILOT_MYSQL_PASSWORD` | MySQL 测试账户密码 |
| `PILOT_PG_PASSWORD` | PostgreSQL 测试账户密码 |
| `PILOT_MSSQL_PASSWORD` | SQL Server Developer 测试账户密码 |

`create-certs.ps1` 生成仅用于 SQL Server 容器的本地测试 CA。Windows 上可用 `-OpenSsl` 指定 Git for Windows 中的 OpenSSL 路径。Compose 中 MySQL 和 PostgreSQL 使用驱动的显式非 TLS 测试设置。如需验证这两种驱动的 TLS，可用 `PILOT_MYSQL_TLS`、`PILOT_PG_TLS` 设置为 `verify`，并配置相应 `*_CA_CERT` 及启用了 TLS 的测试实例。

验收后可运行 `docker compose -f tests/database/compose.yaml stop` 停止测试容器。
