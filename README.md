# PvZ's Ultimate Calculator

集成诸常用键控炮阵计算器的非交互式 CLI / MCP 工具，便于 AI Agent 使用。

采用的时间单位为 cs；炮的时机两种时间基准相同，冰与核的时机为 AvZ 生效时刻（`seml` 子命令仍以 `avzTime` 字段为准）；列单位为格（1 格 = 80 px），以炮落点为基准。
行以爆炸物为主语称呼（收上行 / 收本行 / 收下行；两行 = 本行 + 下行，三行 = 上行 + 本行 + 下行）。
术语与约定见 `puc docs conventions`、`puc://docs/conventions` 或 [doc/conventions.md](doc/conventions.md)。

## 构建与使用

```sh
# 构建
cargo build --release

# 添加至 Claude Code
claude mcp add --scope user --transport stdio puc "C:\path\to\puc" mcp-server

# 添加至 Codex
codex mcp add puc "C:\path\to\puc" mcp-server
```

输出语言在运行时选择（`--lang zh|en` 或 `PUC_LANG` 环境变量，默认 `zh`）。

不需要 MCP 服务端时可去掉异步栈：`cargo build --release --no-default-features`。

## 子命令

### `puc intercept "<command>"`: 拦截计算器

有状态指令流：同次调用内用 `;` 分隔多条指令，场合与波次状态在分号间保留。

```sh
puc intercept "pe; wave 1 400 800; delay 8.8"
# delay row=1,5 col=8.8 garg_rows=[1,2,5,6] intercept=212~230 eat=410 iceable=446
```

完整语法：`puc docs intercept`、`puc://docs/intercept`（MCP 资源）或 [doc/intercept.md](doc/intercept.md)。
与原版游戏相比的简化假设：`puc docs intercept-assumptions`、`puc://docs/intercept-assumptions` 或 [doc/intercept-assumptions.md](doc/intercept-assumptions.md)。

### `puc coord`: 落点计算器

给定炮或毁灭菇的爆炸生效时机，输出各僵尸的 x 区间与收上行 / 收本行 / 收下行的全伤落点列区间。

```sh
puc coord <时间> [--wave normal|flag] [--scene de|pe|re] [--kind cob|doom]
                 [--roof-tail 1-8] [--x 最小[,最大]] [--zombies ...] [--ice t1,t2,...]
```

`--kind doom` 计算核武落点：命中范围上下各 3 行，输出 7 列（收上3行…收本行…收下3行）。核武时机为生效时刻（种植阶段生效，看到的是上一刻末的僵尸位置，与 `intercept` 的 `doom` 一致），须 ≥ 1；`time` 的核武窗口同理。

旗帜波僵尸的出生 x 比普通波大 40；撑杆、冰车、投篮、巨人例外（与普通波相同）。

`--ice` 为冰的 AvZ 生效时刻（本波时钟，≥0 且递增，可多次；不能与 `--x` 同用）。坐标由内置模型实时计算（不再查表），规则见 `puc docs conventions` 的「位置模型」。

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

给定热过渡时机，输出后院 / 前院收两行、收三行及屋顶各炮尾列的同收落点列区间（区间为空时显示 `—(左~右)`）。  
加 `--wave-len` 时额外输出巨人坐标与炸虚落点（上一波巨人在其时钟 `波长 + 冰时机` 受冰；`--ice` ≤ 0 为不用冰）。

```sh
puc ipp <热过渡时机> [--wave-len 加速波波长] [--ice 冰时机]
```

### `puc seml`: SEML 模拟器

解析 SEML 场景文件，调用内置 PvZ 模拟器，输出模拟测试结果。

```sh
puc seml [--compact] [--strict] [--csv <目标>] [--threads <N>] [类型] <文件>
```

省略类型时取文件首行的 `#! <类型>` 预设（如 `#! pos`）。

| 类型 | 说明 |
| --- | --- |
| `pos` | 坐标 / 到达时刻分布 |
| `smash` | 红眼砸率 |
| `explode` | 炮伤随时间变化 |
| `refresh` | 刷新意外率 |
| `pogo` | 各时刻全收跳跳的炮落点范围 |
| `survive` | 受击率 / 存活统计 |
| `reuse` | 用炮复用计算（纯时间计算，不跑模拟器） |

`--compact` 省略明细；`--strict` 遇未知行报错（默认跳过；所选测试不使用的已知参数总是报错）；`--csv` 额外导出 CSV；`--threads` 设置模拟线程数（默认为逻辑核心数的一半）。

完整语法：`puc docs seml`、`puc://docs/seml`（MCP 资源）或 [doc/seml.md](doc/seml.md)。

### `puc docs`: 离线文档

输出编译进 puc 的 Markdown 文档，不依赖网络或源码目录。

```sh
puc docs <conventions|seml|intercept|intercept-assumptions>
```

### `puc mcp-server`: MCP 服务端

将所有子命令作为工具暴露，通过标准 stdio 提供 MCP 服务。

## 致谢

- [拦截计算器](https://github.com/Rottenham/pvz-interception-calculator-rust)（`puc intercept` 基于此重写）
- [万能表](https://www.bilibili.com/opus/952670329504792593)（`coord` / `time` / `extreme` / `ipp` 的计算方法来源；坐标现由内置模型计算）
- [pvz-emulator](https://github.com/Rottenham/pvz-emulator-examples)（`puc seml` 内置模拟器）
- [SEML](https://github.com/Rottenham/seml)（SEML 语法）
