import type { CapacitorConfig } from '@capacitor/cli';

const config: CapacitorConfig = {
  appId: 'tn.oussamma.meds',
  appName: 'Oussamma Meds',
  webDir: 'dist',
  android: {
    allowMixedContent: true,
    backgroundColor: '#f6f3ee',
  },
  plugins: {
    LocalNotifications: {
      iconColor: '#145374',
    },
  },
};

export default config;
