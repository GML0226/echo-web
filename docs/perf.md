# Echo 安装版性能与稳定性记录

只记录已安装的 release 构建。预算来自[技术架构 §5](ARCHITECTURE.md)，验收范围见[路线图 B3](ROADMAP.md)。尚无安装版实测记录，不能用编译成功、单测或调试截图作为达标证明。

## 每个候选版本记录一次

| 日期、版本 / 提交、环境 | 后台 1 小时工作集：均值 / 峰值 | 平均 CPU | UI 工作集 / 冷启动 | 后台 / UI / 安装包体积 | 每日写入 | 7 天结果、异常及复测 |
|---|---|---|---|---|---|---|
| 目标（非实测） | 常驻 < 8 MB，另列峰值 | < 0.1% | < 60 MB / < 400 ms | 后台 < 3 MB，其余记录实测值 | < 2 MB | 无崩溃、无无法解释的数据缺口或重复 |

记录 Windows 版本、逻辑核数、DPI、渲染器与是否虚拟机。数据只包含统计结果，不附个人数据库、应用列表或完整路径。未测的列写「未测」，不要填 0。

## 体积与界面

- 体积取自同一轮 `scripts/package.ps1` 输出，确认安装后的两个 exe 与该版本一致。
- UI 冷启动从启动主进程到首页首帧可交互，记录测试条件与次数。打开主页静置 10 秒，确认没有仪式卡片或出图子进程，再测工作集；关闭后确认主进程退出。

```powershell
Get-Process Echo | Select-Object Id, @{n='WorkingSet(MB)';e={[math]::Round($_.WorkingSet64/1MB,2)}}
```

## 后台 1 小时采样

开机自启并正常使用至少 30 分钟后关闭界面。以下命令仅读取进程指标，每分钟采样一次；测试期间正常使用，不进入睡眠。CPU 按逻辑核数归一化。后台退出或重启应单独记录为异常，不跨进程拼接数据。

```powershell
$daemon = @(Get-Process -Name EchoDaemon -ErrorAction Stop)
if ($daemon.Count -ne 1) { throw '请确认只有一个待测后台实例' }
$p = $daemon[0]
$cpuStart = $p.TotalProcessorTime.TotalSeconds
$timer = [Diagnostics.Stopwatch]::StartNew()
$samples = foreach ($i in 1..60) {
    Start-Sleep -Seconds 60
    $p.Refresh()
    if ($p.HasExited) { throw '后台已退出，请记录异常并重新测试' }
    $p.WorkingSet64 / 1MB
}
$cpuSeconds = $p.TotalProcessorTime.TotalSeconds - $cpuStart
$elapsed = $timer.Elapsed.TotalSeconds
$memory = $samples | Measure-Object -Average -Maximum
[pscustomobject]@{
    Samples = $memory.Count
    MeanMB = [math]::Round($memory.Average, 2)
    PeakMB = [math]::Round($memory.Maximum, 2)
    AverageCpuPercent = [math]::Round(100 * $cpuSeconds / $elapsed / [Environment]::ProcessorCount, 4)
}
```

## 7 天使用

按[手动清单](TESTING.md)覆盖换日、锁屏、睡眠、熄屏、暂停与排除。每天对照已知使用片段、落盘状态与异常日志。记录后台进程的写入字节增量，按进程生命周期分段；数据库文件净增长不等于写入量。发现异常时记录版本、触发步骤、影响时段与复测结果。
