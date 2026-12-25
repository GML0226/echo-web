# 字体

界面字体是 **HarmonyOS Sans**（DESIGN.md 第 2、12 节）。

## 现有

| 文件 | 说明 |
|---|---|
| `HarmonyOS_Sans_Regular.ttf` | 拉丁版 Regular（1031 个字形，**不含中文**），复制自本机用户字体目录 |

核对结果：字体 name 表里只有版权声明 `Copyright 2021 Huawei Device Co., Ltd. All Rights Reserved.`，
**没有内嵌许可说明（name ID 13/14 为空）**；OS/2 `fsType = 8`（允许可编辑嵌入）。
字体元数据不替代再分发授权。发布前需核对华为官方许可及署名要求。
**若随软件分发，请将官方许可原文放到本目录（`LICENSE-HarmonyOS-Sans.txt`），补全[随安装包分发的声明](../../installer/THIRD-PARTY-NOTICES.txt)及关于页；若无法确认许可，应从构建中排除字体文件。**

## 使用简体中文字体时

如选择随程序分发 HarmonyOS Sans，需在核对授权后使用华为官方的 **SC（简体中文）** 版本。请放入下列文件，文件名保持官方包里的原名：

| 文件名 | 字重 | 用途 |
|---|---|---|
| `HarmonyOS_Sans_SC_Regular.ttf` | 400 | 正文 |
| `HarmonyOS_Sans_SC_Medium.ttf` | 500 | 标题、按钮、侧边栏选中项 |
| `HarmonyOS_Sans_SC_Bold.ttf` | 700 | 大数字、页面标题 |

拉丁版的 `HarmonyOS_Sans_Medium.ttf` / `HarmonyOS_Sans_Bold.ttf` 可选（SC 版已包含拉丁字符，一般不需要）。
重新编译后，[build.rs](../../crates/echo-ui/build.rs) 扫描并嵌入字体，[fonts.rs](../../crates/echo-ui/src/fonts.rs) 在启动时注册并检查字重。
字重不齐时回退到系统的 Microsoft YaHei UI。回退只影响显示，不代表构建产物没有嵌入字体。
