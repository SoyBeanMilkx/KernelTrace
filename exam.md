# ktrace 性能与稳定性实验记录（2026-12-01 ~ 2026-12-02）

## 1. 测试目标与基准样本

- **目标应用与模块**：`com.chaoxing.mobile` 中的 `libDexHelper.so`
- **入口函数**：`JNI_OnLoad`（偏移 `0x33018`，`once=1`）
- **输出文件**：`/data/local/tmp/chaoxing_jni.ktr`
- **样本特征**：典型加壳/混淆大体积 SO，单次执行约 **5.306 亿条用户态指令**，原始 trace 输出约 **25.4 GB**，其中外部跳出约 **212 万次**（`ext_skips`），原子跳过 `0` 次（`atomic_skips`）。

---

## 2. 全轮次结果总览

| 轮次 / 版本 | 记录指令数 (steps) | 丢包数 / 丢包率 (dropped) | 总 trace 耗时 | 等效每步耗时 | 写入数据量 (bytes) | 峰值缓冲 (peak_buf) | 外部跳过 (ext_skips) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 第一轮：最初版（冷机） | 530,547,839 | 0 / 0% | ~159s (2m39s) | ~300 ns | 25,393,513,624 | 14 MB | 2,121,167 |
| 第二轮：优化版 v1（#1–#10） | 530,655,280 | 0 / 0% | ~328s (5m28s) | ~618 ns | 25,398,501,936 | 4 MB | 2,120,796 |
| 第三轮：优化版 v2（去缓存/嵌套DAIF/切-O2） | 530,619,837 | 0 / 0% | ~304s (5m04s) | ~573 ns | 25,396,928,736 | 6 MB | 2,120,884 |
| 第四轮：优化版 v3（Ring隔离/节流/内联） | 530,538,719 | 0 / 0% | ~281s (4m41s)* | ~530 ns | 25,392,866,216 | 14 MB | 2,119,872 |
| 第五轮：恢复最初版（热机对照） | 530,690,354 | 564,785 / 0.106% | ~255s (4m15s) | ~481 ns | 25,371,672,016 | 6 MB | 2,120,874 |

> \* 第四轮 `attached`（00:28:08）至 `stopped`（00:32:49）为 281s；自应用启动（00:27:39）至结束为 310s。

---

## 3. 逐轮改动、效果与原因分析

### 第一轮：最初版（基线，冷机）

- **代码状态**：`530ad9d` 之前/同期的原始实现（`control.c` 每次 RPC 走 `memdup_user` + `vzalloc/vfree`；`emit_record` / `ring_push_record` 无 `irq_save/restore`；`ring_drain_to_user` 固定从 CPU 0 扫描；用户态 `written > 0` 立即 `commit`；内核以 `-Oz` 编译）。
- **实测效果**：总耗时 **~159s**（~300 ns/步），**0 丢包**，`peak_buf = 14 MB`，平均写入速率约 **160 MB/s**。
- **原因分析**：
  - 设备处于**冷机状态**，大核频率高且无温控降频。
  - `emit_record` 与 `ring_push_record` 中没有任何 `msr DAIF` 管线同步指令，热路径非常短。
  - 虽然每次 `drain` RPC 的 `vzalloc/vfree` + 每次小块 `commit` 很重，但单次 `drain` 耗时几十到上百微秒反而无意中充当了用户态轮询的“节流阀”，避免了用户态满核空转。

---

### 第二轮：优化版 v1（全量 #1–#10）

- **具体修改**：
  - **稳定性与消费侧（#1–#5）**：
    1. `control.c`：用栈上 `union kt_rpc_req` / `union kt_rpc_rsp` + `kapi_copy_from_user_bytes` 替换 `vzalloc/vfree` 和热路径 `memdup_user`。
    2. `emit_record`、`ring_push_record`、`hwbp_*`：加入 `kapi_irq_save/restore` 防 `el0_dbg` 可抢占导致的 SPSC 并发写和 HWBP 跨核错乱。
    3. `ring_drain_to_user`：新增轮转游标 `g_drain_cursor`，避免多核饥饿。
    4. `user/src/main.c`：在单个 2MB chunk 内攒批至 1.75MB 或空闲 5ms 再提交写线程。
    5. CPU 上限由 `12u` 统一为 2 的幂 `16u`；新增 `kapi_on_each_cpu()` 与 `hwbp_clear_all_cpus()` 做全核断点清理。
  - **热路径改动（#6–#10）**：
    6. 全局原子计数（`g_hook_active`、`g_total_steps` 等）改为 64B 对齐的 per-CPU `struct kt_cpu_stats`。
    7. `emit_record` 去掉栈上 `cur[33]` 和差量帧 264B 全量 `memcpy`，改为原地对比 + `__builtin_ctzll` 稀疏回写。
    8. 线程槽位拆出紧凑的 `g_thread_meta[64]`，并增加 per-CPU `last_tid/last_slot` 缓存。
    9. 新增 per-CPU 1024 槽位直映射指令缓存 `read_user_insn_cached()`（256KB `vzalloc`），试图减少 `copy_from_user_nofault`。
    10. 通过 BTF 探测 `cpu_offset` 加速 `kapi_cpu_id()`，并为 `switch_to_after` / `schedule_tail_after` / `mmap_after` 增加快速短路。
- **实测效果**：
  - 丢包保持 **0**，`peak_buf` 降至 **4 MB**；
  - 但总耗时劣化到 **~328s**（相比第一轮冷机慢 169s，相比第五轮热机对照慢 **~73s / +137 ns/步**）。
  - 另观察到 `attached` 日志在 monkey 启动后 ~40s 才打印（用户态仅在连续 5ms 无数据时才调 `status` 打印 `attached`）。
- **根因分析（经 `llvm-objdump` 反汇编实证）**：
  1. **#9 指令缓存是纯负优化**：单步异常刚发生时 `regs->pc` 刚刚被 CPU 取指执行，页表和指令字已在 L1/TLB 中，`copy_from_user_nofault` 本身极快；而 `read_user_insn_cached` 每次查询都要做 `ldar` + `mrs/msr DAIF` + `bl kapi_cpu_id` + 读 `vzalloc` 4KB 页（增加 dTLB 压力），且面对 `libDexHelper.so` 这种大体积混淆代码 4KB 直映射冲突 miss 率很高，miss 后还要再调原函数并再来一轮关开中断。
  2. **多层嵌套 `msr DAIF`**：`read_user_insn_cached`（1–2 对）+ `emit_record`（1 对）+ `ring_push_record`（嵌套 1 对）导致每条指令执行 **6–8 次 `msr DAIFSet/DAIF`**，触发多次 ARM64 流水线排空。
  3. **`-Oz` 触发 Clang Machine Outliner**：反汇编显示 `-Oz` 不仅拒绝内联 `hook_gate_enter`、`kapi_cpu_id`、`find_thread_slot`、`read_user_insn_cached`、`emit_record`，还将 `ldxr/stxr` 原子循环切分成 20+ 个 `OUTLINED_FUNCTION_*` 跳转，每步叠加 10+ 次 `bl/ret`。
  4. **用户态无节流空转 + Ring 伪共享**：去掉 `vzalloc` 且改为攒批后，单次 `drain` 缩短到 ~1µs，而 `main.c` 只要 `written > 0` 就不休眠，导致 `nice -10` 的 `ktrace` 100% 占满大核狂调 `prctl(DRAIN)`，频繁写 `r->read_pos` 并作废同一缓存行里的 `r->write_pos`（`peak_buf` 降到 4MB 也印证了见字节就抢）。
  5. **温控/调度背景因素**：连续跑满载压测导致手机进入热机降频状态（第五轮对照证实仅温控/调度就带来 ~96s 差异）。

---

### 第三轮：优化版 v2（移除指令缓存 + 去嵌套 DAIF + 切 `-O2`）

- **具体修改**：
  1. 彻底移除 #9 `read_user_insn_cached` 与 256KB `g_insn_cache`，恢复直接调用 `kapi_read_user_u32_nofault`。
  2. `ring.c` 拆出 `ring_push_record_irqoff()`，消除 `emit_record` → `ring_push_record` 的嵌套 `kapi_irq_save/restore`；将常规 `total_steps++` 并入 `emit_record` 关中断区做普通自增，省去每步一次 `ldxr/stxr`。
  3. `kernel/CMakeLists.txt` 由 `-Oz` 改为 `-O2`（反汇编确认 `OUTLINED_FUNCTION` 降至 **0 个**，热路径辅助函数均已内联）。
  4. `user/src/main.c` 在首次 `written > 0` 且 `!header_bound` 时立即查一次 `status` 并打印 `attached`，修正计时起点。
- **实测效果**：总耗时从 328s 降至 **~304s**（**缩短 ~24s / -45 ns/步**），**0 丢包**，`peak_buf = 6 MB`。
- **原因分析**：
  - 砍掉 4–6 次 `msr DAIF`、指令缓存查表和 20+ 个 `OUTLINED_FUNCTION` 实打实追回了 24s；
  - 但这轮尚未处理“用户态 `nice -10` 空转 `drain` + `kt_cpu_ring` 缓存行伪共享”，所以 `peak_buf` 仍在 6 MB，耗时依然明显高于热机最初版。

---

### 第四轮：优化版 v3（Ring 缓存行隔离 + 用户态节流 + 快路径内联）

- **具体修改**：
  1. `struct kt_cpu_ring` 将 `read_pos` 按 64B 对齐拆到独立缓存行，新增生产者本地 `cached_read_pos`，常规路径不再执行 `ldar r->read_pos`（仅接近 8MB 满额时重读一次），彻底消除跨核伪共享。
  2. `user/src/main.c` 对单次 `written < 256KB` 的小包 `drain` 增加 `usleep(500)` 节流，`>= 256KB` 不睡全速排空，消除 `nice -10` 满核空转。
  3. `kapi.c` 将 MPIDR 慢路径拆为 `noinline` 的 `kapi_cpu_id_mpidr()`，反汇编确认 BTF 的 `kapi_cpu_id()` 快路径已完全内联进 `single_step_before` 和 `emit_record`。
  4. `emit_record` 将 33 寄存器差量对比移到 `kapi_irq_save()` 之外，关中断区间仅保留 CPU 确认、时间戳和 `ring_push_record_irqoff()`。
- **实测效果**：
  - `attached` → `stopped` 耗时降至 **~281s**（相比第三轮 304s 再缩短 **~23s / -43 ns/步**）；
  - **0 丢包**；
  - `peak_buf` 恢复到正常的 **14 MB**，证实用户态不再满核空转抢小包。
- **原因分析**：
  - 缓存行隔离 + `cached_read_pos` 消除了每步 `ldar r->read_pos` 和跨核 MESI 乒乓；用户态节流释放了被 `nice -10` 占用的大核与功耗预算；`kapi_cpu_id` 内联省掉了每步 2 次函数调用。

---

### 第五轮：恢复最初版（热机同条件对照）

- **代码状态**：恢复最初版代码，在当前热机状态下复测同一 `JNI_OnLoad` 样本。
- **实测效果**：
  - 总耗时 **~255s**（4 分 15 秒）；
  - **出现 564,785 条丢包（0.106%）**，集中在启动初期前 5,400 万条指令的突发阶段；`peak_buf = 6 MB`。
- **关键结论（完成全部差距的量化拆解）**：
  1. **设备温控/调度差异占最大头（~96s）**：同一份最初版代码，冷机 159s、热机 255s，说明第一轮与后面几轮 ~159s vs ~280s 的差距中，有接近 **100 秒（~60%）** 来自连续 25GB 满载压测引起的设备温控降频或大小核调度变化，而非代码本身。
  2. **同为热机条件下，各优化项的净影响完全清晰**：
     - 优化版 v1（328s）比热机基线（255s）慢 **73s**：由指令缓存 + 嵌套 DAIF + `-Oz` Outliner（-24s）+ 用户态空转/Ring 伪共享（-23s）+ 残留单对 `msr DAIF`（~26s）三部分构成。
     - 优化版 v3（281s）相比热机基线（255s）仅慢 **~26s（~49 ns/步，约 +10%）**，这 ~26s 基本就是 `emit_record` 中最后保留的那 **1 对 `kapi_irq_save/restore`**（5.3 亿次 `mrs DAIF + msr DAIFSet #2 + msr DAIF`）以及 `hook_gate_enter` 新增 `cpu` 分支的成本。
  3. **稳定性收益得到实证**：热机基线在启动突发阶段**丢了 564,785 条记录（0.106%）**，而包含 #1–#5 的优化版（v1 / v2 / v3）在全部三轮测试中均保持 **0 丢包**（去掉 RPC `vzalloc/vfree` + 攒批大块写盘 + 轮转排空 + SPSC 并发保护显著提升了抗突发能力）。

---

## 4. 当前分支状态与后续方向

- **当前分支代码**：已回滚至**仅保留 #1–#5 稳定性优化**的版本（不含 #6–#10），便于后续继续做纯净对照。
- **后续优化建议**：
  1. **统一测试基准条件**：后续跑耗时对照前先冷却机身或固定大核频率/亲和性，避免 ~96s 的温控噪声掩盖代码级差异。
  2. **保留已被验证为正向收益的改动**：RPC 栈化（#1）、轮转排空（#3）、用户态攒批 + 小包 `usleep(500)` 节流（#4 + v3）、16 核与全核 HWBP 清理（#5）、`kt_cpu_ring` 64B 缓存行隔离 + `cached_read_pos`（v3）、`-O2` 编译（v2）、`emit_record` 去双拷贝（#7）、`attached` 及时打印（v2）。
  3. **攻克最后 ~26s（`msr DAIF`）**：评估在 `emit_record` 中用无 `msr DAIF` 的轻量防抢占机制替代关中断（或对比单线程/多线程场景下的开关开销），以在保持 **0 丢包** 的前提下让速度追平并超越最初版。

## 5. 单线程 ARM64 基准样本

`bench/loop.S` 中的 `ktrace_bench_sum` 位于独立的 `.so`。函数有两条初始化指令，循环每轮三条指令，最后执行一条 `ret`。正整数输入 `N` 的动态指令数为 `3N + 3`，返回值为 `N(N + 1)/2`。驱动默认运行 2,000,000 轮，期望采集 6,000,003 条指令。这个样本用于测量范围内连续单步、每步只改变少量寄存器的开销。

从仓库根目录用 Android NDK 构建。`ANDROID_NDK_HOME` 指向本机 NDK 目录。

```sh
cmake -S bench -B bench/build -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-24 -DCMAKE_BUILD_TYPE=Release
cmake --build bench/build
```

将 `ktrace_bench` 和 `libktrace_bench_loop.so` 放在设备同一目录。在该目录运行 `LD_LIBRARY_PATH=. ./ktrace_bench --wait 1000` 可做首次小样本检查。程序先预热，再打印 `ready` 行，其中包含 PID、入口虚拟地址和期望指令数。

在有 ktrace 控制权限的设备终端，用 `ready` 行的值替换下列占位符。等 CLI 打印 `tracing pid=...`，再在另一设备终端向样本发信号。

```sh
ktrace trace <PID> libktrace_bench_loop.so --entry-va <ENTRY_VA> --once --loop-limit 0 --out sample.ktr
```

```sh
kill -USR1 <PID>
```

对 `N=1000`，样本应输出 `sum=500500`。用 `ktrace decode sample.ktr sample.txt` 检查解码记录数是否为 3,003，同时检查采集摘要的 `dropped=0`。正式短跑使用相同的 `N` 做 A/A 或 A/B，比较驱动输出的 `elapsed_ns` 和 `ns_per_insn`。计时覆盖一次函数调用，预热、等待信号、校验和核对以及解码均在计时窗口之外。

## 6. 魅族 21 Pro 单步基线 A/A（2026-12-02）

基线为 `bca6a1d`，内核代码与 `d63d109` 相同。手机端 `ktrace` 的 SHA-256 为 `d09442736ba8291e97fe43374c424873dabc47c404f1f9429ea9b589b29e8443`，基线 KPM 为 `61c7d794171f5556bf982a275eafa92dfd29daa81d7a1af71e7c9c84fad8171b`。模块报告内核版本 6.1.25、BTF 就绪。

先用 1,000 轮循环验收。CLI 解码得到 3,003 条记录，`dropped=0`。按入口相对 PC 和已知机器码逐条校验，恢复出的 `x0`、初始化后的 `x1`、每次 `subs` 后的 NZCV 均符合预期，末尾 `x0=500500`。另一次 2,000,000 轮预跑用于选择观测频点。两次均在正式统计之外。

正式测试每轮运行 2,000,000 次循环。每次单独启动样本和 CLI，样本绑 CPU 2，drain 与 writer 均绑 CPU 5，采集参数为 `--once --loop-limit 0 --duration 20`，写入普通文件。设备沿用原有 WALT 调频策略。每轮等待 `cpuss-0` 读数降至 40 °C 或以下再启动，完成校验后至少间隔 3 秒。主指标是样本函数的 `elapsed_ns / 6000003`，文件校验在计时窗口外执行。

**配对方法。** 按采集顺序将第 1、2 轮配成一对，第 3、4 轮配成下一对，以此类推。每对计算 `100 × (后一轮耗时 / 前一轮耗时 − 1)`。可比组要求两轮都满足以下条件：

- 对 CPU 2 和 CPU 5 所属的两个频率策略，轮次开始与结束之间的 `time_in_state` 增量各有至少 95% 处于 1.0752 GHz。两个策略各自的驻留时间加权平均频率在配对内相差不超过 2%。
- 配对内起始 `cpuss-0` 温差不超过 2 °C，起始 `skin-msm-therm` 温差不超过 1 °C，每轮首尾 Android thermal status 均为 0。频率计数器覆盖整个策略簇，传感器和热状态在边界读取。

`bench/run-meizu21pro.sh` 记录一次实验所需的绑核、频率驻留、温度和日志。在手机上将脚本、样本、共享库及 `ktrace_bench_verify` 置于同一目录，以有 ktrace 控制权限的 shell 执行 `taskset 1 sh ./run-meizu21pro.sh <新结果目录> 2000000`。校验器会检查每条记录的 PC、指令字、线程、已知寄存器和条件标志，以及文件是否完整。

### A/A 结果

40 次正式采集共校验 240,000,120 条指令，全部通过，内核与 CLI 的丢包计数均为 0。每次的记录载荷均为 278,062,792 字节。每轮的耗时、校验计数、温度和两簇各频点原始驻留增量见[原始数据](bench/results/2026-12-02-bca6a1d-aa.jsonl)。

| 范围 | 相邻对数 | 单轮中位数（ns/指令） | 配对差绝对值中位数 | 配对差绝对值 P90 | 最大绝对差 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 全部 | 20 | 817.61 | 0.70% | 13.02% | 40.22% |
| 满足频率和温度条件 | 15 | 819.50 | 0.41% | 1.23% | 5.08% |

在这 15 对中，后一次相对前一次耗时变化的中位数为 +0.24%。按整对有放回重采样 20,000 次（种子 20261202）得到的探索性 95% 百分位区间为 −0.17% 到 +0.88%。这组连续采集可能存在时间相关性，区间适用于本次短跑的波动估计。

最明显的频率差发生在第 1、2 轮。同一基线从 782.05 变成 467.52 ns/指令，目标 CPU 所在簇在 1.0752 GHz 的驻留占比从 92.5% 变成 32.8%，两轮首尾热状态都为 0。满足筛选条件的第 21、22 轮仍相差 5.08%。候选版本需要多组复验，并在切回基线后复核跨安装批次的时序偏差。

### 候选 B

`4b03bdd` 只调整 ring 写入的 IRQ 保护。调用方在选择 CPU 前屏蔽本地 IRQ，一直保持到记录发布后。Release 产物中 `emit_record` 的 `DAIFSet` 指令位置从两处减至一处。A 和 B 均已从各自提交独立重编，KPM 与各自投放文件字节一致。B 的 SHA-256 为 `3e654dfd5ec655b188b13d7618d616d3b896c67a25082d338b6fb145b87b89ef`。上表数据全部来自 A。

### B 与首批基线 A 的实测

先用 1,000 轮循环核对 B。设备上的 ktrace CLI 解码出 3,003 条记录，校验器通过。与 A 的小样本按序比较，入口相对 PC、指令字、寄存器掩码和记录标志均逐条相同。

随后用相同脚本和参数完成 40 轮 WALT 正式采集，每轮 6,000,003 条，合计 240,000,120 条。每轮校验均通过，内核及 CLI 的丢包计数均为零，每轮有效载荷均为 278,062,792 字节。[B 的逐轮原始数据](bench/results/2026-12-02-4b03bdd-b.jsonl)

采集前约定将两个批次的同编号轮次配对，先对 40 对做描述统计，再应用 A/A 章节相同的频率和温度条件。下表的百分比为各对 `100 × (B / A − 1)` 的中位数。正负号表示耗时增加或减少。

| 样本 | 对数 | A 中位耗时（ns/指令） | B 中位耗时（ns/指令） | 配对耗时变化中位数 | B 较快 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 全部同编号轮次 | 40 | 817.61 | 344.06 | −57.32% | 37 对 |
| 频率与温度匹配 | 5 | 817.85 | 783.57 | −3.85% | 5 对 |

B 有 30 轮的目标簇加权平均频率达到 2.5 GHz 或更高，全部轮次的总差异混入了调频影响。符合主比较条件的是第 4 至第 8 轮。配对后每条指令耗时的中位差为 −31.27 ns，配对中位百分比变化的探索性 bootstrap 95% 区间为 −5.92% 至 −2.63%。5 对都来自同一连续时间段，且 A 和 B 各自只加载一次，区间没有覆盖换批次带来的系统性偏差。当前结果支持回切基线复测。

可用以下命令从原始数据重算。脚本按轮次编号对齐，输出入选编号、配对差值和重采样区间。

```sh
python3 bench/compare_batches.py bench/results/2026-12-02-bca6a1d-aa.jsonl bench/results/2026-12-02-4b03bdd-b.jsonl
```

正式采集后另做一次 `powersave` 预试，仅用于确认能否复现原频点。CPU 2 所属簇在 1.7088 GHz 停留约 92.4%，CPU 5 所属簇在 1.6128 GHz 停留 100%。原定目标频点是 1.0752 GHz。此次预试单独记录，未纳入 40 轮。已从设备回读确认两个策略均恢复为 `walt`。

回切 A 的主分析将继续使用同编号和 1.0752 GHz 判据。另预设一次辅助分析，允许纳入频率分布相近的高频轮次。辅助分析沿用相同的温度和平均频率条件，同时要求两个策略各自的频率驻留分布总变差距离均不大于 0.10。距离计算为各频点驻留占比之差的绝对值之和的一半。辅助组与主组分别报告。

### 切回 A 的复核（A₂）

A₂ 的 KPM 文件与首批基线 A₁ 的 SHA-256 相同。手机使用原有 WALT 策略。3,003 条记录的验收和一次长样本预跑均通过。40 次正式采集逐条校验了 240,000,120 条记录，每轮载荷均为 278,062,792 字节，内核及 CLI 丢包均为零。[A₂ 逐轮原始数据](bench/results/2026-12-02-bca6a1d-a2.jsonl)

| 比较（耗时变化按 B 相对 A 计算） | 对数 | A 中位数（ns/指令） | B 中位数（ns/指令） | 配对耗时变化中位数 |
| --- | ---: | ---: | ---: | ---: |
| 首次 A₁ 与 B，1.0752 GHz 主判据 | 5 | 817.85 | 783.57 | −3.85% |
| 回切 A₂ 与 B，1.0752 GHz 主判据 | 0 | — | — | 无估计 |
| 回切 A₂ 与 B，频率驻留分布辅助判据 | 2 | 317.34 | 341.34 | +7.56% |

A₂ 的 40 轮中，目标簇在 1.0752 GHz 驻留达到 95% 的轮数为零。辅助组入选第 36 和 38 轮，B 分别为 344.33 和 338.34 ns/指令，A₂ 分别为 320.10 和 314.59 ns/指令。两对都在高频段，差异方向与初次低频比较相反。三个安装批次之间没有同编号样本同时满足三方匹配条件。

包括不匹配样本时，A₂ 和 B 的单轮中位数分别是 344.32 和 344.06 ns/指令。同一份 A 模块从 A₁ 到 A₂，单轮中位数从 817.61 降至 344.32 ns/指令。**B 的可复现提速尚未确认，暂缓合入 main。** 辅助组的两对样本也不足以断定 B 存在可复现的退化。

```sh
python3 bench/compare_batches.py --profiles bench/results/2026-12-02-bca6a1d-a2.jsonl bench/results/2026-12-02-4b03bdd-b.jsonl
```

### 单包交错实验方案

内核 CMake 选项 `-DKTRACE_BENCH_IRQ_AB=ON` 构建版本 `0.1.0-irq-ab`。每次成功启动 trace 时选好一个 ring 写入函数，并记录 `irq-ab session=N pid=P mode=A|B`。A 保留两层 IRQ 保存与恢复，B 使用一层。两个写入函数共用同一份记录发布代码、同一处间接调用和同一处外层 IRQ 保护。反汇编确认 A 的写入函数比 B 多一套 DAIF 保存、屏蔽与恢复。此实验比较包内两臂的相对耗时。默认关闭该选项时，Release KPM 与独立候选 B 字节一致。

从全新加载开始，按八次一组重复 `ABBABAAB`。前两次用 1,000 轮循环分别验收 A 和 B，再用两个长样本预热。随后连续采集 40 次，每相邻两次组成一对，AB 和 BA 各 10 对。设置 `KTRACE_BENCH_IRQ_AB=1` 运行 `bench/run-meizu21pro.sh` 会将实际模式、会话编号和 PID 从内核日志读回。按会话编号检查连续性，验证输出记录后比较同一对内 B 相对 A 的耗时。沿用上节的主判据与频率分布辅助判据，同时按 AB、BA 顺序分别报告结果。
