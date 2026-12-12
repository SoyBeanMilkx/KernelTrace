# ktrace 开发交接

更新于 2026-12-12，工作分支为 `cortex`。先读 [AGENTS.md](AGENTS.md)，再看本页的待办和验证记录。

**当前还缺同一台 Android 真机上重构前后的对照结果。** 文件写入、兼容性和离线分析已有回归测试。尚不能确认端到端耗时是否变化，也不能凭文件能打开就认定日志完整。

## 换电脑后从这里继续

在已有仓库中先执行 `git status -sb`，确认本机改动已妥善保留，再同步分支。

```sh
git fetch origin
git switch cortex
git pull --ff-only origin cortex
git log -3 --oneline
```

如果本地与远端已分叉，先查看 `git log --left-right --oneline HEAD...origin/cortex`，保留两边的工作。原始日志、分析归档、构建目录和设备端文件不会随 Git 同步。

| 提交 | 内容 |
| --- | --- |
| `ad40a8a` | 本次重构前的对照版本 |
| `9fbc1fd` | kernel 状态统计、CLI 重构、文件保护和故障测试 |
| `0b29189` | Cortex 分析工具、工作区交互和回归测试 |

## 下一步工作

1. **本地构建。** 由开发者在家里分别编译 KPM 和 CLI，记录提交号、工具链和构建类型。内核构建依赖仓库外的 KernelPatch，路径由 [kernel/CMakeLists.txt](kernel/CMakeLists.txt) 中的 `KP_DIR` 指定。不要沿用另一台电脑的 CMake 缓存。
2. **补齐端到端对照。** 使用自有的、输出可预期的固定测试样本。保持设备、输入、参数、日志内容和输出位置一致。冷启动与预热后的数据分开，交错运行新旧版本。分别记录实际运行与文件收尾时间，保留每轮数据和配对差值。用户未指定可接受的性能降幅，先报告绝对值、百分比和波动。
3. **逐项核对输出。** 对照样本的预期事件、顺序、寄存器变化、快照、映射和符号。用 Cortex 打开文件，核对关键步号。单独记录写入失败、提前结束或缺少可选元数据的情况，保留失败样本。
4. **根据证据决定后续修改。** 先定位差异发生在哪个阶段，再决定是否要改。不要为提高速度默认关闭符号或快照，也不要取消写入错误检查。把结果补到本页。当前没有安排合并到 `main`。

建议每轮保留以下记录，填写实际值，缺失项写“未知”。不要把原始日志、设备凭据或本机私有路径提交到仓库。

| 版本与轮次 | 样本与参数 | 冷热状态与温度 | 运行 / 收尾 / 总耗时 | 退出码与结束原因 | 产出 / 接收 / 写入字节 | 丢失与异常计数 | 内容核对 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 待测 | | | | | | | |

## 如何判断结果

- 新版状态可用时，核对 `produced`、`received` 和 `bytes`。三者分别表示产出、接收和写入的正文大小，均不包括文件头和文件尾。相等只能证明字节数对得上。旧版返回 `accounting=unavailable` 时，不能把缺失值当作零。
- `total_steps` 与文件记录数的统计口径不同。单条指令可伴随快照记录。还需核对 `dropped` 的指令与快照分项、`slot_failures`、`record_errors`、`loop_breaks` 和 `reason`。循环上限触发会标记为未完成。
- CLI 先写同目录临时文件，完成校验、同步和关闭后才替换目标。旧文件和新文件会暂时同时占用空间。失败时检查退出码、标准错误和 `.partial.*`，原路径可能仍是上一次的文件。单个库的符号不可用会打印警告。
- 旧版固定 64 次收尾在合成积压场景下无法保证排空。这个实验不能证明历史真机记录恰好丢了多少条。

## 已验证的范围

| 检查 | 结果及边界 |
| --- | --- |
| Android Release 目标文件编译 | kernel 和 user 共 26 个 C 源文件，零警告。未完成真机运行验收 |
| 文件回归 | macOS 主机和 Android 16 ARM64 临时模拟器各通过 8 组、41 个合成场景。模拟器使用替身接口，没有加载 KPM |
| 数据兼容 | 旧状态前 96 字节、KTR 元数据前 48 字节和 40 字节记录头保持兼容。Cortex 读回了指令、快照、映射和符号 |
| Cortex | Rust 工作区 26 项测试、前端 19 项测试和生产构建通过 |

模拟器每轮写入 144 MiB 合成数据。下表为新旧版本配对耗时差的中位数，正数表示新版更慢。

| 写入方式 | 对照组数 | 到程序返回 | 两边都等待文件同步 |
| --- | ---: | ---: | ---: |
| 连续提交 | 12 | +71.10 ms | −0.54 ms |
| 分批提交 | 6 | +4.83 ms | −5.69 ms |

新版在返回前执行一次 `fsync`。两边采用相同同步口径后差异较小。此表只衡量写文件，不能换算成真机 Trace 耗时。

## 可重复的本机检查

从仓库根目录运行。C 测试需要 Python 3、宿主 C 编译器和 pthread。前端测试使用 Node.js 24，首次在新机器运行时先在 `cortex/gui` 执行 `npm ci`。

```sh
python3 user/tests/test_output.py -v
cmp kernel/include/abi.h user/include/abi.h
cargo test --manifest-path cortex/Cargo.toml --workspace --locked
(cd cortex/gui && node --test tests/*.test.mjs && npm run build)
```

## 代码入口与设计约定

- **Kernel / User** 各自维护 `include/abi.h`，变更时核对两份布局。状态统计见 [kernel/src/trace/session.c](kernel/src/trace/session.c) 和 [kernel/src/ring.c](kernel/src/ring.c)。
- **CLI** 从 [user/main.c](user/main.c) 分派命令。`user/src/` 下的 `options.c`、`config.c` 和 `session.c` 负责参数、配置和会话。`writer.c`、`output.c`、`trailer.c` 和 `report.c` 负责异步写入、文件替换、元数据和最终报告。回归入口为 [test_output.py](user/tests/test_output.py)。
- **Cortex** 已有同函数多次调用拆分、按线程回放、ARM64 反汇编、内存访问还原、映射与符号解析、调用图。本次同步了控制流图与归档缓存、循环和热点、控制依赖、动态切片导出、Trace Diff、条件搜索、书签、备注及函数别名。
- **界面** 操作优先放在对应对象的右键菜单。复用已有选择器、弹窗和缩放控件，复查窄面板、长文本、主题切换和大文件场景。
