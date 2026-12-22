# Chinese terms

**Not approved yet.** The test page is in Simplified Chinese as well as English, and these are the terms it uses. They
were chosen without a Chinese-speaking power engineer. One should read this list, then the page, before the page is
relied on or the guides are translated.

For each term: is it what an engineer who works on battery storage in China would say? If not, write the better word in
the last column. Some other words that were considered are given.

| English | Chinese | Meaning here | Others considered | Better |
|---|---|---|---|---|
| import | 取电 | power taken from the grid | 下网、受电、购电 | |
| export | 馈电 | power given to the grid | 上网、送电、售电 | |
| import limit (MIC) | 取电限值（MIC） | agreed with the network operator | 最大需量、受电容量 | |
| export limit (MEC) | 馈电限值（MEC） | agreed with the network operator | 上网功率限值、防逆流限值 | |
| network operator | 电网公司 |  |  | |
| grid connection, boundary | 并网点 | where the site meets the public network | 公共连接点（PCC）、关口 | |
| site | 场站 | everything behind that connection | 园区、站点 | |
| device | 设备 | the battery cabinet, with its converters and chargers | 储能一体机、光储充一体机 | |
| grid converter | 并网变流器 | between the AC bus and the DC bus | 储能变流器（PCS） | |
| AC bus, DC bus | 交流母线、直流母线 |  |  | |
| uncontrolled flows | 不可控功率 | load and solar that Flux Edge can only measure |  | |
| load | 负荷 |  | 负载 | |
| solar | 光伏 |  |  | |
| charge, discharge | 充电、放电 | of the battery |  | |
| reserve | 保留电量 | energy kept back; trading does not use it | 备用电量、SOC 下限 | |
| stop energy | 停止电量 | the level at which a charge or discharge ends |  | |
| own use | 自用电 | what the device itself takes | 站用电、辅助用电 | |
| highest phase | 最大相电流 | current in the most loaded of the three phases |  | |
| trading | 交易 | mode and limits sent by Flux Edge | 调度、市场交易 | |
| site limits | 场站限值 | what the device may take or give now, sent every second |  | |
| reduced limit | 降额限值 | used when the site message is lost |  | |
| fallback | 后备模式 | used when the trading message is lost | 回退模式、默认模式 | |
| lost | 已丢失 | a message has not come in time | 超时、通信中断 | |
| control loop | 控制环 | the node's one-second loop | 控制回路、控制循环 | |
| power setpoint | 功率设定值 | sent by the node to the hardware | 功率指令 | |
| watchdog | 看门狗 | stops the device when it hears nothing | 通信超时保护 | |
| trip device | 跳闸装置 | separate equipment that disconnects the device | 脱扣装置、保护继电器 | |
| standby | 待机 | no charge, no discharge |  | |
| hung | 卡死 | the program has stopped working but has not ended | 死机、无响应 | |
| fault | 故障 |  |  | |
| ramping up | 爬升中 | import rising step by step |  | |
| rating | 额定值 | the most the hardware can do |  | |
| chargers | 充电桩 | for vehicles |  | |
| virtual hardware | 虚拟硬件 | the simulated device | 仿真硬件 | |
| full-charge | 充满 | charge as fast as the limits allow | 满功率充电 | |
| full-discharge | 放空 | discharge as fast as the limits allow | 满功率放电 | |
| match-load | 跟随负荷 | the battery covers what the cars draw |  | |
| match-solar | 跟随光伏 | charge from solar only |  | |
| hold | 保持 | neither charge nor discharge |  | |

The first two matter most, because nearly every number on the page is one or the other.

Mode names, register names and setting names stay in English, as that is what is sent and what the files contain. The
page shows the Chinese beside the mode names.

To change a term, change it everywhere in `crates/vflux/ui/lang/zh-CN.json`, and here.
