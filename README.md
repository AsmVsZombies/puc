# PvZ's Ultimate Calculator

《植物大战僵尸》键控炮阵计算器。可在命令行计算落点、时机和拦截区间，运行 SEML 模拟，也可通过 MCP 接入 AI 助手。

## 安装与使用

PyPI 包名为 `puc-cli`，命令为 `puc`。预编译包面向 Windows（32 位 x86 和 64 位 x86-64）、Linux x86-64（glibc 2.28 及以上）和搭载 Apple 芯片的 macOS。
在 Windows 上从 PyPI 安装时，安装工具会按所用 Python 的位数选择对应的包。
安装 [uv](https://docs.astral.sh/uv/getting-started/installation/) 后，用以下命令安装并查看求解示例。

```sh
uv tool install puc-cli
puc --version
puc docs examples
```

用 `uv tool upgrade puc-cli` 更新。若安装后找不到 `puc`，运行 `uv tool update-shell` 后重新打开终端。
只想试用时可直接运行 `uvx --from puc-cli puc coord 400`。
也可从 [GitHub Releases](https://github.com/AsmVsZombies/puc/releases) 下载对应平台的压缩包，解压后直接运行 `puc`。
下载独立版 `puc.exe` 时，32 位 Windows 选文件名含 `i686-pc-windows-msvc` 的压缩包，64 位 Windows 选 `x86_64-pc-windows-msvc`。

### 接入 MCP

装好 uv 后，按所用客户端选择一条命令。

```sh
claude mcp add --scope user --transport stdio puc -- uvx --from puc-cli puc mcp-server
codex mcp add puc -- uvx --from puc-cli puc mcp-server
```

若已安装 `puc`，也可将 `uvx --from puc-cli puc mcp-server` 换成 `puc mcp-server`。

### 从源码构建

需要 Rust 工具链和支持 C++17 的编译器。在 Git 仓库根目录拉取模拟器子模块并构建。

```sh
git submodule update --init --recursive
cargo build --release --locked
```

可执行文件位于 `target/release/`。仅构建命令行工具可加 `--no-default-features` 关闭 MCP 服务端。

## 使用约定

默认输出中文，可用 `--lang zh|en` 或环境变量 `PUC_LANG` 选择语言。

时间单位为厘秒（cs）。炮的时机在炮等效时间与 AvZ 时间下相同，冰与核用 AvZ 生效时刻（`seml` 以 `avzTime` 字段为准）。列以炮落点为基准，1 格 = 80 px。
行以爆炸物为主语，分为收上行、收本行、收下行。两行指本行 + 下行，三行指上行 + 本行 + 下行。

| 文档 | 命令行 | MCP 资源 |
| --- | --- | --- |
| [术语与约定](https://github.com/AsmVsZombies/puc/blob/main/doc/conventions.md) | `puc docs conventions` | `puc://docs/conventions` |
| [求解示例](https://github.com/AsmVsZombies/puc/blob/main/doc/examples.md) | `puc docs examples` | `puc://docs/examples` |
| [拦截指令语法](https://github.com/AsmVsZombies/puc/blob/main/doc/intercept.md) | `puc docs intercept` | `puc://docs/intercept` |
| [SEML 语法](https://github.com/AsmVsZombies/puc/blob/main/doc/seml.md) | `puc docs seml` | `puc://docs/seml` |

## 子命令

### `puc intercept "<command>"`: 拦截计算器

有状态指令流：同次调用内用 `;` 分隔多条指令，场地与波次状态在分号间保留。

```sh
puc intercept "pe; wave 1 400 800; delay 8.8"
# delay row=1,5 col=8.8 garg_rows=[1,2,5,6] intercept=212~230 eat=410 iceable=446
```

完整语法与模型的简化见 `puc docs intercept`。

### `puc coord`: 落点计算器

给定炮或毁灭菇的爆炸生效时机，输出各僵尸的 x 区间与收上行 / 收本行 / 收下行的全伤落点列区间。

```sh
puc coord <时间> [--wave normal|flag] [--scene de|pe|re] [--kind cob|doom]
                 [--roof-tail 1-8] [--x 最小[,最大]] [--zombies ...] [--ice t1,t2,...]
```

炮落点限 0～9.9875 列（0～799px），按最近像素计算。`--kind doom` 计算核武落点，上下各 3 行。
核武在种植阶段生效，看到的是上一刻末的僵尸位置，时机须 ≥ 1。`time` 的核武窗口同理。

正常轨迹按场地、波型和目标行过滤，显式选择不可能的类型会报错。`coord --x` 允许假设坐标，只计算几何命中范围。

旗帜波僵尸的出生 x 比普通波大 40；撑杆、冰车、投篮、巨人例外（与普通波相同）。

`--ice` 为冰的 AvZ 生效时刻（本波时钟，≥0 且递增，可多次；不能与 `--x` 同用）。坐标极值的含义与冰的规则见 `puc docs conventions` 的「坐标极值」「游戏机制」。

### `puc time`: 时机计算器

落点计算器的逆运算：给定落点，输出全收各行僵尸的爆炸生效时机区间。

```sh
puc time <de|pe|re> <cob|doom> <行> <列> [--wave normal|flag] [--roof-tail 1-8] [--zombies ...]
         [--ice t1,t2,...]
```

### `puc extreme`: 快慢速计算器

计算快速/慢速巨人、梯子或小丑在给定行走时间后的坐标，并给出对应全收落点列（`two_rows` / `three_rows_pe` / `three_rows_de` / `just_safe`）。

```sh
puc extreme [--fast|--slow] [--type garg|ladder|jack] [--ice t1,t2,...] <行走时间>...
```

多个行走时间为同行叠加段；`--ice` 对每段各自的时钟生效。`garg` 额外输出落点列；`ladder`/`jack` 仅输出坐标。

### `puc ipp`: 热过渡

给定热过渡时机，前院和后院计算同收整批冰车与矿工的落点区间（含已转身的矿工），屋顶按炮尾列计算全收冰车的最左落点。
目标尚未全部进入可伤范围时显示 `—`，两个区间没有交集时显示 `—(左~右)`。
加 `--wave-len` 时额外输出巨人坐标与炸虚落点（上一波巨人在其时钟 `波长 + 冰时机` 受冰；`--ice` ≤ 0 为不用冰）。

```sh
puc ipp <热过渡时机> [--wave-len 加速波波长] [--ice 冰时机]
```

### `puc seml`: SEML 模拟器

解析 SEML 文件，调用内置 PvZ 模拟器，输出模拟测试结果。

```sh
puc seml [--compact] [--strict] [--csv <目标>] [--threads <N>] [类型] <文件>
```

省略类型时取文件首行的 `#! <类型>` 预设（如 `#! pos`）。

| 类型 | 说明 |
| --- | --- |
| `pos` | 坐标 / 到达时刻分布，`types:白鬼` 或 `红鬼` 可观察巨人投出的小鬼，`types:舞伴` 可观察舞王召唤的伴舞 |
| `smash` | 每只红眼砸中保护植物的概率，按行汇总 |
| `explode` | 炮伤随时间变化 |
| `refresh` | 刷新意外率 |
| `pogo` | 各时刻全收跳跳的炮落点范围 |
| `survive` | 受击率 / 存活统计 |
| `reuse` | 用炮复用计算（纯时间计算，不跑模拟器） |

`--compact` 省略明细，`--strict` 让未知头部参数报错（默认跳过），`--csv` 额外导出 CSV，`--threads` 设置模拟线程数（默认为逻辑核心数的一半）。

完整语法见 `puc docs seml`。

### `puc docs`: 离线文档

输出编译进 puc 的 Markdown 文档，不依赖网络或源码目录。

```sh
puc docs <conventions|seml|intercept|examples>
```

### `puc mcp-server`: MCP 服务端

通过标准输入输出提供六个计算和模拟工具。四份离线文档以 MCP 资源提供。

## 致谢

- [拦截计算器](https://github.com/Rottenham/pvz-interception-calculator-rust)（`puc intercept` 基于此重写）
- [万能表](https://www.bilibili.com/opus/952670329504792593)（`coord` / `time` / `extreme` / `ipp` 的计算方法来源）
- [pvz-emulator](https://github.com/Rottenham/pvz-emulator-examples)（`puc seml` 内置模拟器）
- [SEML](https://github.com/Rottenham/seml)（SEML 语法）
