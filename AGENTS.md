# miyu-voice 仓库的规矩

这个仓库是 Miyu 的三个语音软件包：`voice-input`（语音识别）、`say`（语音合成）、`voice-assistant`（语音助手）。通用的规矩照核心仓库 `miyu-agent/miyu` 的 `AGENTS.md`，下面是这三个包自己的几条。

1. **只走协议**：三个包都是第三方写法的软件包，只用核心仓库 `docs/zh/dev/`、`docs/zh/reference/` 里写明的东西，收发用开发包 `miyu-ext`（`miyu-agent/miyu-sdk`）。缺什么就补进核心或开发包，不给这几个包开后门，也不依赖核心的 crate。
2. **设计在核心仓库**：`internal/designs/20-语音.md`（三个包、总线上的名字和每个方法的形状），`internal/designs/67-总线.md`（`provides`、`plugs`、`bus.call`）。这里的 `docs/` 只放施工单和登记簿。
3. **包之间只照名字调**：`voice-assistant` 调 `stt`、`tts`，不写 `voice-input`、`say` 的包名；社区引擎照 `stt.engine`、`tts.engine` 接。界面和通讯平台也只认名字。
4. **给模型看的字**（`say` 工具的说明、参数、结果）写英文短句，一件工具最多三句；每一处都记进 `docs/prompt-ledger.md`。给人看的字（清单里的名字、配置项）写中英日三种语言。
5. **sherpa-onnx 的库**：先运行 `tools/sherpa-lib.sh`（Windows 上没有 bash 的运行 `tools/sherpa-lib.ps1`），照 `tools/sherpa-onnx.lock` 钉死的 SHA-256 下载、校验；`.cargo/config.toml` 一直指着那里，没运行过的编译不过，不让 sherpa-onnx-sys 自己下载。运行时下载的识别模型同样钉 SHA-256（`crates/miyu-voice-input/src/model.rs`）。
6. **三个平台**：Linux、macOS（Apple 芯片）、Windows 都要能编译、能运行，CI 三台。测试不依赖跑测试的机器有麦克风、音箱、网络：录音、放音、云端合成都隔在一层接口后面，测试里换成假的。
7. **文件规模**：每个 `.rs` 不超过 500 行（测试也算）；测试放在各模块的 `tests.rs`。
8. **一步一个分支**：`step/<编号>-<几个字>`，三台 CI 绿了再交给核心仓库的维护者复核、合并，附上自查清单。碰到界面（终端、网页）或通讯平台的改动，这里只出协议的形状，界面和通讯平台由它们各自的仓库改。
9. **旧版只当证据**：旧版 Miyu 0.7.4 的语音代码（唤醒规程、过滤、麦克风接线的教训）可以参考，代码不整块搬。
