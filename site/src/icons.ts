import broadcast from '../../apps/windows/assets/phosphor/fill/broadcast-fill.svg?url';
import mobile from '../../apps/windows/assets/phosphor/fill/device-mobile-fill.svg?url';
import headphones from '../../apps/windows/assets/phosphor/fill/headphones-fill.svg?url';
import microphone from '../../apps/windows/assets/phosphor/fill/microphone-fill.svg?url';
import monitor from '../../apps/windows/assets/phosphor/fill/monitor-play-fill.svg?url';
import speaker from '../../apps/windows/assets/phosphor/fill/speaker-high-fill.svg?url';
import wifi from '../../apps/windows/assets/phosphor/fill/wifi-high-fill.svg?url';
import windows from '../../apps/windows/assets/phosphor/regular/windows-logo.svg?url';
import android from '../../apps/windows/assets/phosphor/regular/android-logo.svg?url';
import apple from '../../apps/windows/assets/phosphor/regular/apple-logo.svg?url';

const icons = {
  broadcast,
  'device-mobile': mobile,
  headphones,
  microphone,
  'monitor-play': monitor,
  'speaker-high': speaker,
  'wifi-high': wifi,
  windows,
  android,
  apple,
};

export type IconName = keyof typeof icons;

export const iconUrl = (name: IconName) => icons[name];
