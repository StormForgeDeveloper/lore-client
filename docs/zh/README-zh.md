<div align="center">
  <img src="../../assets/app-icon.svg" alt="Lore Client 应用图标" width="112" height="112">
  <h1>Lore Client</h1>
  <p><strong>专为 <a href="https://github.com/EpicGames/lore">Epic Games Lore</a> 打造的可视化桌面工作区。</strong></p>
  <p>在一个专注的工作区中浏览修订、准备更改，并管理大型游戏工程与二进制资产。</p>
  <p>
    <img src="https://img.shields.io/badge/状态-预览版-d99a2b" alt="项目状态：预览版">
    <img src="https://img.shields.io/github/package-json/v/StormForgeDeveloper/lore-client?color=78a4ff&amp;label=%E7%89%88%E6%9C%AC" alt="从 package.json 读取的版本">
    <img src="https://img.shields.io/badge/桌面框架-Tauri%202-24c8d8?logo=tauri&amp;logoColor=white" alt="桌面框架：Tauri 2">
    <img src="https://img.shields.io/badge/平台-Windows%20%7C%20Linux%20%7C%20macOS-59636e" alt="支持平台：Windows、Linux 和 macOS">
    <a href="../../LICENSE.txt"><img src="https://img.shields.io/badge/许可证-MIT-3f8f6b" alt="许可证：MIT"></a>
  </p>
  <p><a href="../../README.md">English</a> · 简体中文</p>
</div>

---

![默认紧凑布局下的修订历史](../img/lore-client-revision-history-dark-zh.png)

## 开始使用

1. 从本 fork 的[发布页](https://github.com/StormForgeDeveloper/lore-client/releases)下载 Windows 客户端，或从[上游发布页](https://github.com/ArnoChenFx/lore-client/releases)获取 Linux 和 macOS 版本。桌面应用已内置 Lore。
2. 打开本地仓库，在已有目录中初始化仓库，或连接 Lore 服务器克隆项目。
3. 在 **浏览** 中查看本地文件，在 **历史** 中查阅修订，在 **变更** 中准备提交。

### 预编译 Windows 版本（StormForge dev-web）

完整的 Fishing 工作区安装（包括 Lore CLI 和工作区初始化脚本）请参阅 [Fishing 工作区安装指南](https://github.com/StormForgeDeveloper/FishingOnline/tree/main/HowTo%2FWorkspaceSetup)。

从 [dev-web-0.16 Release](https://github.com/StormForgeDeveloper/lore-client/releases/tag/dev-web-0.16) 下载预编译的 Windows x64 安装包：

- [`Lore.Client_0.2.25_x64-setup.exe`](https://github.com/StormForgeDeveloper/lore-client/releases/download/dev-web-0.16/Lore.Client_0.2.25_x64-setup.exe)
- [`latest.json`](https://github.com/StormForgeDeveloper/lore-client/releases/download/dev-web-0.16/latest.json)
- [`SHA256SUMS.txt`](https://github.com/StormForgeDeveloper/lore-client/releases/download/dev-web-0.16/SHA256SUMS.txt)

0.2.25 版本基于 `dev-web-0.16` 分支和 SFLore 0.16.1 编译，包含用于 `lore://dev-web.stormforge.art:4137` 的浏览器登录补丁；应用内更新使用本 fork 的 `latest.json` 清单。

安装程序会同时安装 **Lore Client** 和补丁版 `lore.exe` CLI（`0.16.0+local`）到 `%USERPROFILE%\bin`，并在需要时加入用户 `PATH`。

1. 运行安装程序并启动 **Lore Client**。
2. 打开 **浏览远程仓库**，输入 `lore://dev-web.stormforge.art:4137`，并使用拥有 `lore-user` 角色的账号登录。
3. 克隆仓库，或打开已有的本地 Lore 工作区。

### 其他平台与源码构建

如需从源码构建，请将 `dev-web-0.16` 分支检出到 SFLore v0.16.1 工作区旁（`../SFLore`），并参阅[开发者指南](DEVELOPMENT.md)。当前 fork 未发布 Linux/macOS 安装包；标准上游构建请使用[上游 Releases](https://github.com/ArnoChenFx/lore-client/releases)。

## 切换仓库和工作视图

打开 **当前仓库**，按名称或本地路径查找仓库，拖动列表项即可调整顺序。**同步** 和 **推送** 旁的数字分别表示当前分支落后和领先的修订数。

默认使用双栏布局。点击 **当前分支** 可查找分支和标签。需要反复对照历史时，在 **视图** 菜单中勾选 **显示分支和标签侧栏**。左侧展开两棵树后，顶部会隐藏分支下拉框，收起侧栏即可恢复。客户端会记住布局、历史列、语言和主题偏好。

[查看仓库切换和侧栏操作图解](manual/03-工作区与导航.md)

## 浏览文件与预览资产

展开本地目录，选择文件即可预览内容。你可以查看文件历史、用默认应用打开文件，或从已修改的文件直接跳到 **变更** 查看差异。

![固定分支和标签侧栏后浏览示例项目文件](../img/lore-client-browse-zh.png)

客户端支持预览纹理、模型、音频、字体、PDF 和压缩包目录。无需启动编辑器即可查看支持的 Unreal、Unity、Godot 和 Blender 资产信息。大型项目还可以查看文件依赖图、设置选择性同步规则、管理 Layer 和链接仓库。

## 检查并提交更改

按文件或目录暂存更改，用内置视图或外部工具比较差异，再创建修订。编辑共享资产前可以查看协作锁。遇到冲突时，可以直接在客户端处理，也可以调用已配置的合并工具。

![未暂存和已暂存文件，以及当前文件的差异](../img/lore-client-local-changes-light-zh.png)

## 查阅历史与管理分支

沿当前分支浏览修订，或切换到拓扑图查看合并关系。每条修订都可以查看作者、说明、变更文件和完整文件树。你还可以比较分支、拣选或撤销修订，并为重要版本创建标签。

![本地分支、远端分支与修订文件树](../img/lore-client-branch-overview-dark-zh.png)

## 与团队协作

浏览远端项目、发布本地仓库，在操作记录中跟踪进度。通过 **客户端设置 → 账户** 管理登录身份，为不同仓库指定不同账户。通过 **仓库 → 设置** 管理当前仓库的服务器地址、同步规则和维护工具。

Lore Client 仍处于预览阶段。用于生产仓库前，请先验证关键工作流。

## 文档

- [使用手册](manual/README.md)
- [开发者指南](DEVELOPMENT.md)
- [English user guide](../../README.md)
- [English user manual](../en/manual/README.md)
- [English developer guide](../en/DEVELOPMENT.md)
