# EWEADN X87 控制中心 — 前端

纯原生 ES module + CSS，无构建步骤、无外部依赖。生产环境中由 Tauri 外壳加载
（`apps/gui/src-tauri`），开发时可以直接用任意静态服务器在浏览器里预览：此时
`window.__TAURI__` 不存在，`mock/tauri-mock.js` 会接管全部 20 个后端命令和
`app://snapshot` / `app://theme` / `app://toast` 三个事件。

## 本地预览

```bash
cd apps/gui/ui
/usr/bin/python3 -m http.server 8811 --bind 127.0.0.1
# 浏览器打开:
#   http://127.0.0.1:8811/index.html?theme=dark&page=overview
```

URL 参数：

| 参数 | 取值 | 说明 |
| --- | --- | --- |
| `theme` | `light` / `dark` | 强制主题（默认跟随系统） |
| `page` | `overview` / `profiles` / `keymap` / `lighting` / `performance` / `settings` | 直接打开指定页面 |
| `disconnected` | `1` | 模拟键盘未连接 |
| `daemon` | `off` | 模拟守护进程未运行 |

## 文件结构

```
index.html              外壳 + 主题预置（防白屏闪烁）
css/base.css            设计变量（light/dark 两套）、控件基座
css/layout.css          侧栏 / 顶栏 / 内容网格 / 响应式
css/components.css      键帽、灯效预览动画、dialog/drawer/toast
css/pages.css           六个页面的版式
js/api.js               invoke/listen 边界，缺失 Tauri 时加载 mock
js/state.js             快照存储、选中方案与应用状态、diff 活动流、未应用标记
js/dom.js               h() 元素工厂、toast、焦点陷阱、剪贴板
js/icons.js             内联 SVG 图标集
js/format.js            时间/数值/颜色格式化
js/catalog.js           键位与动作目录查询
js/board.js             87 键键盘组件（真实 18.25u 几何）
js/components.js        分段控件、等级选择、开关、标签页、指标卡
js/main.js              路由、主题、侧栏、顶栏、快照渲染
js/pages/*.js           六个页面模块
mock/tauri-mock.js      浏览器预览用的内存后端
mock/keymap.json        由 scripts/sync-ui-mock.sh 同步的键位数据（勿手改）
mock/actions.json       由 scripts/sync-ui-mock.sh 同步的动作数据（勿手改）
```

数据源的真身在 `crates/eweadn-proto/data/`，通过 `scripts/sync-ui-mock.sh`
同步到 `mock/` 仅供浏览器预览使用；Tauri 生产环境走 `catalog` 命令读取内嵌数据。

## 自检脚本

`scripts/ui-verify.mjs` 会启动一个独立的 Headless Chrome（固定端口 19661，避免与
桌面端调试端口冲突），逐页截图并收集 `Runtime.exceptionThrown` / console 错误。
需要先按上面的方式启动 8811 端口的静态服务器：

```bash
node ../../../scripts/ui-verify.mjs   # 截图输出到 .preview/shots/
```

`.preview/` 目录已在 `.gitignore` 中，仅用于本地验收。
