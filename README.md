# KernelTrace

KernelTrace 是一套面向 Android ARM64 的指令级跟踪与分析工具，支持从应用冷启动开始记录原生函数的执行过程，能在**多线程**日志中单独查看某一次调用

[内核模块][release] 基于 KernelPatch 实现单步跟踪，[ktrace][release] 在设备端将记录写入 `.ktr`，Cortex 在电脑上提供[命令行][release]和[图形界面][release]，支持将分析结果保存为 `.atr` 并复用索引

## 内核 Trace 性能与稳定性

**单次实测平均每分钟约 1.78 亿条指令，采集端报告零丢失**

本次共记录 537,337,730 条指令，生成 23.81 GiB 日志，总耗时 181.01 秒。平均速度按全程耗时计算，包含冷启动和等待操作的时间

内核默认启用背压机制，配合用户态异步写盘，在磁盘写入速度波动时保持采集稳定。采集结束后可分别核对指令与快照丢失数、Q/V 寄存器覆盖情况和停止原因

![KernelTrace 实测吞吐量与采集耗时](docs/images/trace-speed.png)

## ktrace · 设备端采集

- **启动时机**　支持按 PID 跟踪已运行的进程，也能按包名或 UID 等待动态库加载，捕获 `JNI_OnLoad` 等启动早期调用
- **采集范围**　支持按函数入口、模块或地址范围跟踪，可选择是否跟进子函数
- **多线程与多次调用**　同一次采集可记录多个线程和多次入口调用，支持按调用次数、指令步数或时长结束
- **执行现场**　记录 ARM64 指令、通用寄存器和 Q/V 向量寄存器变化，支持符号采集、内存快照和自定义快照规则

加载 [`ktrace.kpm`][release] 后，可按 PID 采集下一次调用，也可用 `--launch` 强制停止并重新启动测试应用。下方偏移仅作示例

```sh
./ktrace trace 1234 libdemo.so --entry 0x1200 --once --out demo.ktr
./ktrace trace --pkg com.example.demo libdemo.so --entry 0x2400 --once --launch --out startup.ktr
```

## Cortex CLI · 离线分析

[`cortex-cli`][release] 的可执行文件名为 `cortex`，支持直接查看日志，也支持通过 JSON API 和批量查询接入分析脚本

| 功能 | 支持的分析 | 命令 |
| --- | --- | --- |
| 指令与调用 | 按线程、入口调用或步号筛选指令，查看调用树、函数参数和返回值 | `decode` · `calls` |
| 控制流与热点 | 还原动态控制流图，分析循环与控制依赖，统计函数自身和含子调用的总步数 | `cfg` · `stats` |
| 内存与字符串 | 还原指定步号的内存内容，查看动态字符串的变化过程与生命周期 | `memory` · `strings` |
| 搜索与引用 | 跨线程搜索数值和立即数，查询内存区间读写历史、寄存器的定义与使用位置 | `search` · `references` |
| 数据依赖 | 正向追踪数据去向，反向追溯数据来源，支持依赖分组、中断诊断和动态切片导出 | `taint` |
| 日志对比 | 定位两次执行首次分歧的步号，对比函数统计 | `diff` |
| 大文件分析 | 检查采集完整性，保存索引，在同一会话内复用已加载的日志 | `check` · `index` · `batch` |

```sh
cortex info demo.ktr
cortex --api 1 index demo.ktr --out demo.atr
cortex --api 1 calls demo.atr --sort-by total_steps --page-size 10
```

## Cortex GUI · 可视化分析

选择线程和调用后，指令、寄存器与内存视图同步定位到同一步。支持调用图、控制流图、时间线、火焰图、污点分析 和 Trace Diff

![Cortex 的指令视图、寄存器变化和多线程时间线](docs/images/trace-view.png)

[release]: https://github.com/SoyBeanMilkx/KernelTrace/releases/latest
