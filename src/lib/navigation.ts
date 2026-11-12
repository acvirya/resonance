import {
  House,
  Compass,
  Library,
  Settings,
  History,
  Music2,
  Heart,
  ListMusic,
  Download,
} from 'lucide-svelte';

export const primaryNavigation = [
  { href: '/', name: 'Home', icon: House },
  { href: '/explore', name: 'Explore', icon: Compass },
  { href: '/library', name: 'Library', icon: Library },
  { href: '/settings', name: 'Settings', icon: Settings },
];

export const libraryNavigation = [
  { href: '/recent', name: 'Recents', icon: History },
  { href: '/collections', name: 'Collections', icon: Music2 },
  { href: '/favorites', name: 'Favorites', icon: Heart },
  { href: '/playlists', name: 'Playlists', icon: ListMusic },
  { href: '/downloads', name: 'Downloads', icon: Download },
];

export function isNavigationActive(pathname: string, href: string): boolean {
  const path = pathname.replace(/\/+$/, '') || '/';
  if (path === href) return true;
  if (href === '/library')
    return libraryNavigation.some((link) => path === link.href || path.startsWith(`${link.href}/`));
  return href !== '/' && path.startsWith(`${href}/`);
}
