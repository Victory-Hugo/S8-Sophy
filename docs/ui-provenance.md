# 桌面界面交付包

追加入口为本地 `Sophy-UI-Kit/Sophy-UI-Kit/START.txt`。使用相同目录内的 README、三份设计与验收规范、预览交互和深浅两套四页参考图。原包的 `CHECKSUMS.sha256` 自身摘要为 `26033195149b321d4a9d592de0d7051e624dcf50473175918a09d2ccf88cb9ac`，与最初开发包的 KIT.sha256 分开核对。

`apps/desktop/src/ui/` 保留原包的样式、分隔条控制器及类型声明、标识、冰川纹理、Inter 400 和 700 字体及 OFL 授权。归属和用途见同目录 NOTICES.md。打包只包含运行所需资源与许可。设计图、示例数值、示例项目和预览脚本不得编译进应用。

在本地设计包目录运行以下检查。浏览器测试只在独立预览页运行，属于设计包自检。正式软件需使用 Rust 计算后的真实交互另测。

```sh
sha256sum -c CHECKSUMS.sha256
node tests/check-kit.cjs
node tests/check-charts.cjs
```
