# 段语言判别：推理引擎选型

> 目标：给定原始 ASCII 缓冲（如 `woyongrust`），为每个字符或每个小段输出语言归属
> `{zh, ja, en}` 与边界，作为 `miuni-lattice` 的语言先验。
>
> 状态：CPU n-gram 基线已实现并接入 `Coordinator`，评估工具为
> `miuni-langid-eval`。

## 1. 先厘清任务

这不是通用语言识别（LID）。通用 LID 看的是成句的自然语言文本；这里看的是
**罗马化输入的切分歧义**：

```text
woyongrust   ->  wo yong | rust
kani         ->  ka ni (拼音) 或 kani (日文罗马字) 或 kani (英文?)
shin         ->  shi n / shin
toukyou      ->  tou kyou (日文) 而不是 tou + kyou 拼音
```

判别证据主要来自三张表，而不是语义：

1. 拼音音节表：某个子串能否切成合法拼音音节。
2. 罗马字音节表：能否切成合法假名音节（含促音、长音、拨音）。
3. 英文词表/前缀：是否命中英文词或高频前缀。

所以正确形态是**加权有限状态格 + 小型学习型打分器**，不是端到端 seq2seq。
模型只调权重，不产生文本，文本仍由各模块词典给出。

推论：**在这类任务上，GPU 不会提升准确率，只影响延迟和可承载的模型规模。**
先做 CPU 版把准确率基线建立起来，再决定是否需要 GPU。

## 2. 纯 CPU 通常已经够用

| 方案 | 体积 | 单次延迟（估算） | 备注 |
| --- | --- | --- | --- |
| 字符 n-gram LM（每语言 3–5 元） | 0.2–2 MB | 微秒级 | 最容易做，可解释 |
| 逻辑回归 / 小型 CRF | < 100 KB | 微秒级 | 特征工程为主 |
| 1D-CNN / BiLSTM（< 1M 参数） | 1–4 MB | 0.2–1 ms | 需要训练数据 |
| 2 层 Transformer（< 5M 参数） | 10–20 MB | 0.5–2 ms | 边际收益通常很小 |
| 0.6B LLM | 400 MB+ | 10–50 ms | 每次按键不可接受 |

输入法每键预算约 5 ms。上面到 Transformer 为止都还能在 CPU 上守住预算，
再大就必须 GPU，且通常已经超出这个任务的实际需要。

## 3. 有 Vulkan 后端的本地推理引擎

### 3.1 对比

| 引擎 | Vulkan | 语言 | 许可 | 适合度 | 说明 |
| --- | --- | --- | --- | --- | --- |
| **ggml** | 原生、成熟 | C | MIT | ★★★★★ | 计算图需手写；与 llama.cpp 同款 Vulkan 后端，经过大量验证 |
| **Burn + burn-wgpu** | wgpu → Vulkan | Rust | MIT/Apache-2.0 | ★★★★★ | Rust 内训练+推理一体，接口最贴近本项目 |
| **ONNX Runtime + WebGPU EP** | Dawn → Vulkan | C/Rust(`ort`) | MIT | ★★★★☆ | 直接吃 PyTorch 导出的 ONNX；Linux 需 `libvulkan.so.1`，插件 EP 接线稍繁琐 |
| **ncnn** | 原生、成熟 | C++ | BSD-3-Clause | ★★★★☆ | 移动端级轻量，CNN 很合适；需要 ONNX→ncnn 转换，Rust 绑定不成熟 |
| **MNN** | Vulkan/Metal/OpenCL | C++ | Apache-2.0 | ★★★☆☆ | 端侧优化好，Rust 生态弱 |
| **onnx-vulkan-rs** | 原生、纯 Rust | Rust | Apache-2.0 | ★★★☆☆ | ORT 插件 EP + 独立引擎，很新，AMD 未充分验证 |
| **candle** | 上游无，需 fork | Rust | Apache-2.0 | ★★☆☆☆ | 上游 Vulkan PR 仍开放，fork 可用但不建议生产依赖 |
| **tract** | 无（纯 CPU） | Rust | MIT/Apache-2.0 | ★★★★☆ | 作为 CPU 基线和回退非常合适 |
| **手写 wgpu / vulkano** | 是 | Rust | — | ★★★☆☆ | 固定小模型可做到 1–2 个 dispatch，延迟最低，工作量最大 |

补充：

- **ONNX Runtime 没有官方 Vulkan EP**。官方跨厂商 GPU 路线是 WebGPU EP
  （Linux 上 Dawn 走 Vulkan）。第三方的 `onnx-vulkan-rs` 通过 ORT 1.23+ 的
  Plugin EP API 实现，项目很年轻。
- **candle 上游**的 Vulkan 仍在 PR 阶段，存在多个 fork（`candle-rocm-vulkan`、
  `FerrisMind/candle` 等）。除非愿意锁 fork，否则不要作为主路径。
- **fastText `lid.176`** 是 126 MB / 917 KB 的通用 LID 模型，不跑 Vulkan，
  且在 1–5 个字符上准确率很差。适合离线清洗语料，不适合逐键判别。

### 3.2 推荐组合

```text
离线：PyTorch 训练 → 导出 ONNX / GGUF
在线：miuni-langid 通过 trait 选择后端
        ├─ CpuNgram  (默认，微秒级)
        ├─ Tract     (ONNX，纯 Rust，CPU)
        ├─ GgmlVk    (Vulkan)
        └─ BurnWgpu  (Vulkan，Rust 内训练)
```

**首选 ggml Vulkan**：体积最小、依赖最少、Vulkan 路径最成熟，适合固定形状的
小模型（几次 matmul + LayerNorm + softmax 可以手写成静态图）。

**次选 Burn + wgpu**：如果希望训练脚本、模型定义、推理都在 Rust 内，且不想维护
C 侧代码。代价是编译时间和依赖体积明显更大。

**如果模型已经在 PyTorch 里**：用 ONNX Runtime + WebGPU EP 最省事，但要接受
插件 EP 的加载方式和版本匹配要求。

## 4. 与本项目的集成方式

模型只输出**先验**，不参与文本生成：

```rust
pub trait LanguagePrior {
    /// 对 buffer[0..len] 的每个位置给出语言对数先验。
    fn score(&self, buffer: &str) -> Vec<[f32; 3]>;
}
```

在 `Coordinator::reanalyze` 中：

```text
edge_cost += -lambda_lang * prior[language][start]
```

约束：

- 模型不能创造候选，只能给已有格边加权。
- 词典/语法模块的硬约束优先于模型先验。
- 权重可配置，用户可以把模型关掉退回纯规则模式。
- 模型缺失或超时时自动回退到 n-gram 或纯规则。

### 4.1 增量推理

不要每键全量重算。缓存前缀 Viterbi 结果，只重算尾部窗口（例如最后 16 个字符）。
这样单键成本与输入长度无关，GPU 才可能划算。

### 4.2 异步与节流

- 推理放在独立线程，latest-wins 队列，绝不阻塞 Wayland 事件循环。
- 组字变化后 20–40 ms 防抖再推理，用户连续击键时合并。
- 硬超时（如 2 ms）后直接用上一次结果，避免卡顿。

## 5. Vulkan 在 niri / Linux 上的实际注意点

- 需要 `libvulkan.so.1` 和 ICD（Mesa RADV / ANV）。niri 本身用 Vulkan 渲染，
  但输入法是独立进程，创建自己的 `VkInstance`/`VkDevice` 即可。
- **持久化 `VkPipelineCache`**：否则每次启动都要重新编译 shader，
  冷启动可能几十到几百毫秒。启动时预热一次并落盘缓存。
- 笔记本上优先 iGPU。每次按键唤醒 dGPU 会显著增加功耗。
  可用设备名或 `DRI_PRIME` 显式选择。
- iGPU 与合成器共享算力，模型要足够小，避免影响渲染帧率。
- 用 compute queue（async compute），但不要假设一定有独立队列。
- 首次运行做一次 warmup，失败则永久回退 CPU，不要把错误暴露到输入路径。

## 6. 训练数据

不需要人工标注，可以合成：

```text
中文段：rime-ice / 万象 的拼音读音
日文段：Mozc 读音、JMdict 假名
英文段：Unlicense 词表 + MIT 频率表
```

随机拼接 2–4 段，记录每段边界和语言，即可生成百万级样本。
本项目已有的词典导入器可以直接产出这份数据，这是模块化架构的一个额外收益。

评估集要单独构造，覆盖：

- 拼音/罗马字同形冲突（`kani`、`shin`、`tou`、`kou`）。
- 大小写混排（`woyongRust`）。
- 数字、符号、URL、邮箱、代码。
- 单字符、超短段（1–2 字符）。

指标用**段级准确率**和**最终提交文本准确率**，不要只看字符准确率。

## 7. 按“从池中选 1–3 种”实现

这是本任务的核心约束：语言池有 N 种并会增长，用户从中选 1 到 3 种拼装，
**不能**为每种组合训练或维护一个模型。

### 7.1 分层

```text
per-language scorer  ← 每种语言一个，可独立训练、独立加载
        ↓
scorer bank          ← 池：按 LanguageId 索引，增删语言不触碰其他语言
        ↓
composition          ← 用当前 assembly 选取评分器、加权、归一化
        ↓
lattice decoder      ← 只认识“当前 assembly 的槽位”
```

关键点：

- **评分器输出原始对数证据**，不做跨语言归一化。归一化必须发生在组合层，
  因为只有组合层知道当前选了哪几种语言。
- **归一化只在被选中的语言上做**：`1` 时退化为单位概率，`1+1` 时是二选一，
  `2+1` 时是三选一。同一套代码，无分支。
- **未选中的语言不参与竞争**，而不是权重设 0。选择和权重是两个概念。
- **换选择不需要重训**，只改变“问哪几个评分器”。

### 7.2 拼装结构

```rust
Assembly                       // 加权组合树
  ├─ Language(id, weight)      // 叶子
  └─ Group(weight, children)   // 2+1、1+1 等

Assembly::single(zh)                        // 1
Assembly::group(1.0, [zh, ja])              // 1+1
Assembly::group(1.0, [pair, en])            // 2+1
```

有效权重沿路径相乘。`MAX_ASSEMBLY_SLOTS = 3` 只是产品上限，
加语言不会改变这个结构。

### 7.3 音节与词典证据

只有 n-gram 时，`woyongrust` 会被切成 `woyon|grust`：字符模型喜欢 `yon`，但它不是合法拼音。

音节和词典证据是**片段级**的，不是字节级：

- `woyong` 可完整切分为拼音音节 → 正证据
- `woyon` 不能 → 负证据
- `rust` 是英文词 → 正证据
- `grust` 既不是词也不是词前缀 → 负证据

数据结构：

- `SyllableTable`：合法音节集合；`segment_count` 判断整段是否可切分，`max_segmentable_prefix` 计算覆盖前缀。
- `WordTable`：词表与前缀集合；忽略长度小于 3 的条目，避免把单音节当成“词”而奖励碎片化。

接口上属于同一个 per-language scorer：

```rust
trait LanguageScorer {
    fn score(&self, buffer: &str) -> Vec<f32>;      // 每字节语言概率（n-gram）
    fn span_evidence(&self, span: &str) -> Option<f32>;  // 片段合法性
}
```

协调器把片段证据按**字节数**摊到对应的格边成本上：

```text
edge.cost -= span_evidence_lambda * evidence * span_bytes
```

按字节摊是刻意的：把一个合法片段拆成两个合法子片段，证据总量基本不变，不会奖励碎片化。

同时存在音节表和词表时取 `max` 而不是相加，避免合法音节段被不完整的词表拖累。

### 7.4 实测结果

池：`zh, ja, en, ko`。每种语言各自训练一次，然后枚举选择。

| 配置 | 三选宏平均 | 二选宏平均 |
| --- | --- | --- |
| 仅 n-gram | 82.18% | 85.75% |
| + 音节表 | 84.42% | 88.17% |
| + 音节表 + 词典 | **87.72%** | **91.04%** |

三选逐项（完整配置）：

| 选择 | 字符准确率 |
| --- | --- |
| zh + ja + en | 85.45% |
| zh + ja + ko | 86.15% |
| zh + en + ko | 90.69% |
| ja + en + ko | 88.58% |

`woyongrust` 的分段从错误的 `woyon|grust` 变为正确的：

```text
zh:woyong  en:rust
```

延迟（identity 模块，最坏情况，每键边数远多于真实模块）：

```text
三选 key_avg ≈ 0.52–0.59 ms, key_p99 ≈ 1.3–1.8 ms
```

真实模块边数远少于此，延迟会明显更低。

### 7.5 加语言只做两件事

1. 在池里加一条语言数据（音节表/词典/训练语料）。
2. 训练该语言的 scorer。

不需要：重训其他语言、新增组合配置、改解码器、改 UI 的“3 个槽位”逻辑。
没有音节表的语言（如英文）只走词表，两者都不需要也不影响其他语言。

运行：

```sh
cargo run --release -p miuni-langid-eval
```

## 8. 结论

1. 这个任务的核心是罗马化切分，不是通用 LID；先做规则 + n-gram，通常足够。
2. 需要 GPU 时，**ggml Vulkan** 或 **Burn + wgpu** 是最现实的两个选择。
   选型前提是“每语言一个 scorer”的结构不变；GPU 后端只是替换 scorer 的实现。
3. 模型只作为 `miuni-lattice` 的语言先验，不能取代模块词典。
4. 池化 + 组合式评分已落地：加语言不重训、不枚举组合、不改解码器。
5. CPU 基线准确率仍不足；在达标前不开启 daemon 的默认先验。
