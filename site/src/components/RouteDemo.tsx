import { useState } from 'react';
import { iconUrl, type IconName } from '../icons';

const inputs = [
  { name: '电脑声音', detail: 'Windows 系统混音', icon: 'monitor-play' },
  { name: '手机麦克风', detail: '移动端音频', icon: 'microphone' },
  { name: '手机画面', detail: '摄像头或屏幕', icon: 'device-mobile' },
] as const;

const outputs = [
  { name: '本机监听', detail: 'Windows 耳机或扬声器', icon: 'headphones' },
  { name: '手机播放', detail: 'Android 或 iOS', icon: 'speaker-high' },
  { name: 'OBS / 会议软件', detail: 'Windows 虚拟设备', icon: 'broadcast' },
] as const;

const scenarios = [
  { label: '多轨混音', bus: '主混音总线', inputs: [0, 1], outputs: [0, 1, 2], detail: '混合电脑声音和手机麦克风，同时本机监听、发往手机，或交给虚拟麦克风。' },
  { label: '电脑声音到手机', bus: '电脑音频', inputs: [0], outputs: [1], detail: '把 Windows 的声音发到手机，用扬声器或手机连接的耳机收听。' },
  { label: '手机画面到电脑', bus: '视频接收', inputs: [2], outputs: [2], detail: '在 Windows 预览手机画面，或通过已配置的虚拟摄像头交给 OBS 和会议软件。' },
] as const;

const waveform = [
  9, 14, 23, 11, 30, 42, 26, 59, 36, 18, 36, 66, 85, 52, 32, 58, 93, 74,
  41, 69, 96, 76, 48, 23, 53, 85, 100, 72, 37, 61, 82, 60, 39, 68, 47, 25,
  16, 33, 46, 24, 12, 22, 14, 7,
];

function RouteGroup({ title, devices, active }: {
  title: string;
  devices: readonly { name: string; detail: string; icon: IconName }[];
  active: readonly number[];
}) {
  return (
    <div>
      <p className="route-label">{title}</p>
      <ul className="grid gap-2">
        {devices.map((device, index) => (
          <li key={device.name} className="route-device" data-active={active.includes(index)}>
            <span aria-hidden="true" className="icon route-icon" style={{ maskImage: `url("${iconUrl(device.icon)}")` }} />
            <span className="min-w-0">
              <span className="route-name">{device.name}</span>
              <span className="route-detail">{device.detail}</span>
            </span>
            <span className="route-dot" aria-hidden="true" />
            <span className="sr-only">{active.includes(index) ? '已接入此示例' : '未接入此示例'}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

export default function RouteDemo() {
  const [selected, setSelected] = useState(0);
  const scenario = scenarios[selected];

  return (
    <div className="console">
      <div className="console-header">
        <div className="console-title">
          <span className="icon console-icon" aria-hidden="true" style={{ maskImage: `url("${iconUrl('broadcast')}")` }} />
          <h2 className="font-semibold">音视频路由</h2>
        </div>
        <span className="demo-label"><span aria-hidden="true" />路由示例</span>
      </div>
      <div className="route-grid" id="route-preview">
        <RouteGroup title="输入来源" devices={inputs} active={scenario.inputs} />
        <div className="bus">
          <p className="route-label">AirRelay</p>
          <div className="bus-signal" aria-hidden="true" data-mode={selected}>
            {selected === 2 ? (
              <span className="icon video-signal" style={{ maskImage: `url("${iconUrl('monitor-play')}")` }} />
            ) : (
              <div className="waveform">
                {waveform.map((height, index) => (
                  <span key={index} style={{ height: `${selected === 1 && index % 3 === 0 ? height / 2 : height}%` }} />
                ))}
              </div>
            )}
          </div>
          <p className="bus-name">{scenario.bus}</p>
        </div>
        <RouteGroup title="输出目标" devices={outputs} active={scenario.outputs} />
      </div>
      <div className="console-footer">
        <div className="scenario-picker" role="group" aria-label="选择路由示例">
          {scenarios.map((item, index) => (
            <button key={item.label} type="button" aria-controls="route-preview" aria-pressed={index === selected} onClick={() => setSelected(index)}>
              {item.label}
            </button>
          ))}
        </div>
        <p className="scenario-detail" aria-live="polite">{scenario.detail}</p>
      </div>
    </div>
  );
}
