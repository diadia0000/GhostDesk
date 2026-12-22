# GhostDesk

讓桌面消失，只留下你跟你的專注。  
GhostDesk 是一款常駐系統匣的 Windows 小工具，一鍵隱藏桌面圖示與工作列，還你一片清靜 ✨

---

## 主要特色

- **隱藏桌面**：圖示與工作列可分開設定，支援多螢幕
- **邊緣喚出工作列**：游標移到工作列所在的螢幕邊緣就會滑出，離開後自動收回
- **專注時段**：15／25／50 分鐘倒數，時間到自動恢復桌面並通知
- **自訂快捷鍵**：在控制面板點一下，直接按下新的組合鍵
- **自訂背景**：支援 PNG、JPEG、BMP、GIF
- **記住設定**：所有設定自動儲存
- **開機自動啟動**：在控制面板開啟
- **命令列控制**：可搭配捷徑或腳本使用
- **單一執行檔**：不需要 DLL 或安裝程式

---

## 操作方式

| 操作方式 | 功能 |
|----------|------|
| `Ctrl + Shift + D` | 顯示／隱藏桌面 |
| `Ctrl + Shift + U` | 開啟控制面板 |
| `Ctrl + Shift + Q` | 退出程式 |
| 滑鼠移至工作列所在的螢幕邊緣 | 暫時顯示工作列 |
| 雙擊系統匣圖示 | 顯示／隱藏控制面板 |
| 右鍵系統匣圖示 | 開啟快速選單 |

以上是預設快捷鍵。要更換時，在控制面板點選該項目後按下新的組合；按 `Backspace` 停用，按 `Esc` 取消。

### 命令列

GhostDesk 已在執行時，命令會轉交給執行中的程式。

| 參數 | 功能 |
|------|------|
| （無） | 在背景啟動 |
| `--show-gui`、`-g` | 開啟控制面板 |
| `--hide`／`--show`／`--toggle` | 隱藏／顯示／切換桌面 |
| `--exit` | 結束程式並恢復桌面 |

> 如果 GhostDesk 被強制結束，工作列沒有回來，執行 `GhostDesk.exe --show` 即可恢復。

### 設定檔

設定存放在 `%APPDATA%\GhostDesk\config.ini`，刪除即可恢復預設值。

---

## 編譯

需要 [Rust](https://rustup.rs) 1.82 以上，以及 MSVC Build Tools 或 MinGW-w64。

```bat
scripts\build.bat           :: 產生 dist\GhostDesk.exe
scripts\build.bat debug     :: 除錯版本（附主控台視窗）
scripts\build.bat test      :: 執行測試
scripts\build.bat clean     :: 清理編譯檔案
```

也可以直接使用 `cargo build --release`。在 Linux 上交叉編譯：

```bash
rustup target add x86_64-pc-windows-gnu   # 另需安裝 mingw-w64
cargo build --release --target x86_64-pc-windows-gnu
```

---

## 專案架構

```text
GhostDesk/
├── src/
│   ├── main.rs        # 進入點
│   ├── cli.rs         # 命令列參數
│   ├── instance.rs    # 單一實例與命令轉送
│   ├── panel.rs       # 控制面板視窗、系統匣選單、訊息迴圈
│   ├── view.rs        # 控制面板的版面與繪製
│   ├── gfx.rs         # GDI／GDI+ 包裝
│   ├── desktop.rs     # 桌面圖示與工作列的隱藏、還原
│   ├── slide.rs       # 工作列滑動動畫
│   ├── hotkeys.rs     # 全域快捷鍵
│   ├── tray.rs        # 系統匣圖示與通知
│   ├── monitor.rs     # CPU 與記憶體用量
│   ├── autostart.rs   # 開機自動啟動
│   ├── config.rs      # 設定檔
│   └── util.rs        # 共用工具
├── resources/         # 圖示、背景圖、manifest
└── scripts/build.bat  # 編譯腳本
```

支援 Windows 10（1703 以上）與 Windows 11。

---

> "有時候，你不是想關掉世界。你只是想把桌面藏起來而已。" — GhostDesk
