export class ConnectivityStore {
  online = $state(typeof navigator === 'undefined' || navigator.onLine !== false);
  connect(): () => void {
    const update = () => {
      this.online = navigator.onLine !== false;
    };
    update();
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }
}
export const connectivity = new ConnectivityStore();
