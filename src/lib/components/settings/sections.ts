import { Activity, AudioLines, Bell, CircleAlert, Info, Database, History, Settings, Sparkles } from 'lucide-svelte';

export const settingsSections = [
  { id: 'general', name: 'General', icon: Settings },
  { id: 'storage', name: 'Storage & Sync', icon: Database },
  { id: 'subscriptions', name: 'Subscriptions', icon: Bell, native: true },
  { id: 'recommendation', name: 'Recommendation System', icon: AudioLines, native: true },
  { id: 'metadata', name: 'Metadata Manager', icon: Sparkles, desktop: true },
  { id: 'tasks', name: 'Background Tasks', icon: Activity, native: true },
  { id: 'events', name: 'Events Log', icon: History, native: true },
  { id: 'errors', name: 'Error Log', icon: CircleAlert, native: true },
  { id: 'about', name: 'About Resonance', icon: Info },
] as const;
