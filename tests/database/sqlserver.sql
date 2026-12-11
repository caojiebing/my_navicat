IF DB_ID(N'pilot_lab') IS NULL CREATE DATABASE pilot_lab;
GO
USE pilot_lab;
GO
IF OBJECT_ID(N'dbo.[连接验收]', N'U') IS NULL
BEGIN
    CREATE TABLE dbo.[连接验收] (id INT PRIMARY KEY, description NVARCHAR(100));
    INSERT INTO dbo.[连接验收] VALUES (1, N'中文记录');
END;
GO
CREATE OR ALTER VIEW dbo.[验收视图] AS SELECT id, description FROM dbo.[连接验收];
GO
