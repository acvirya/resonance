type Options = {
  enabled: boolean;
  onUp?: () => void;
  onDown?: () => void;
  atStart?: () => boolean;
};

/** Vertical gestures coexist with taps, horizontal sliders and native vertical scrolling. */
export function verticalSwipe(element: HTMLElement, initial: Options) {
  let options = initial;
  let start: { x: number; y: number; down: boolean; id: number; claimed: boolean } | null = null;
  let suppressUntil = 0;
  function begin(x: number, y: number, id: number, target: EventTarget | null) {
    start = null;
    if (
      !options.enabled ||
      !(target instanceof Element) ||
      target.closest('input, select, textarea, [contenteditable="true"], [role="menu"]')
    )
      return;
    start = { x, y, id, down: options.atStart?.() ?? true, claimed: false };
  }
  function move(x: number, y: number, event: Event) {
    if (!start) return;
    const dx = x - start.x,
      dy = y - start.y;
    if (Math.max(Math.abs(dx), Math.abs(dy)) < 12) return;
    if (
      Math.abs(dx) > Math.abs(dy) * 0.6 ||
      (dy > 0 ? !start.down || !options.onDown : !options.onUp)
    ) {
      start = null;
      return;
    }
    start.claimed = true;
    if (event.cancelable) event.preventDefault();
  }
  function finish(x: number, y: number) {
    const gesture = start;
    start = null;
    if (!gesture) return;
    const dx = x - gesture.x,
      dy = y - gesture.y;
    if (gesture.claimed) suppressUntil = performance.now() + 350;
    if (Math.abs(dy) < 64 || Math.abs(dx) > Math.abs(dy) * 0.6) return;
    if (dy > 0 && gesture.down) options.onDown?.();
    else if (dy < 0) options.onUp?.();
  }
  const cancel = () => {
    start = null;
  };
  function touchStart(event: TouchEvent) {
    if (event.touches.length !== 1) return cancel();
    const touch = event.touches[0];
    begin(touch.clientX, touch.clientY, touch.identifier, event.target);
  }
  function touchMove(event: TouchEvent) {
    if (event.touches.length !== 1) return cancel();
    const touch = event.touches[0];
    move(touch.clientX, touch.clientY, event);
  }
  function touchEnd(event: TouchEvent) {
    const touch = [...event.changedTouches].find((touch) => touch.identifier === start?.id);
    if (touch) finish(touch.clientX, touch.clientY);
  }
  function pointerDown(event: PointerEvent) {
    if (event.pointerType !== 'touch' && event.button === 0 && event.isPrimary)
      begin(event.clientX, event.clientY, event.pointerId, event.target);
  }
  function pointerMove(event: PointerEvent) {
    if (event.pointerType !== 'touch' && event.pointerId === start?.id)
      move(event.clientX, event.clientY, event);
  }
  function pointerUp(event: PointerEvent) {
    if (event.pointerType !== 'touch' && event.pointerId === start?.id)
      finish(event.clientX, event.clientY);
  }
  function click(event: MouseEvent) {
    if (event.detail && performance.now() < suppressUntil) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }
  element.addEventListener('touchstart', touchStart, { passive: true });
  element.addEventListener('touchmove', touchMove, { passive: false });
  element.addEventListener('touchend', touchEnd);
  element.addEventListener('touchcancel', cancel);
  element.addEventListener('pointerdown', pointerDown);
  window.addEventListener('pointermove', pointerMove);
  window.addEventListener('pointerup', pointerUp);
  window.addEventListener('pointercancel', cancel);
  element.addEventListener('click', click, true);
  return {
    update(next: Options) {
      options = next;
      if (!next.enabled) cancel();
    },
    destroy() {
      element.removeEventListener('touchstart', touchStart);
      element.removeEventListener('touchmove', touchMove);
      element.removeEventListener('touchend', touchEnd);
      element.removeEventListener('touchcancel', cancel);
      element.removeEventListener('pointerdown', pointerDown);
      window.removeEventListener('pointermove', pointerMove);
      window.removeEventListener('pointerup', pointerUp);
      window.removeEventListener('pointercancel', cancel);
      element.removeEventListener('click', click, true);
    },
  };
}
