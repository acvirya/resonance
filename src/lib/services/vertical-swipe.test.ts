import { afterEach, expect, it, vi } from 'vitest';
import { verticalSwipe } from './vertical-swipe';

let dispose = () => {};
afterEach(() => {
  dispose();
  document.body.replaceChildren();
});
function setup(atStart = true) {
  const element = document.createElement('div');
  element.innerHTML = '<button>Play</button><input type="range">';
  document.body.append(element);
  const onUp = vi.fn(),
    onDown = vi.fn();
  const action = verticalSwipe(element, { enabled: true, onUp, onDown, atStart: () => atStart });
  dispose = action.destroy;
  function pointer(target: EventTarget, type: string, x: number, y: number) {
    const event = new MouseEvent(type, {
      bubbles: true,
      cancelable: true,
      button: 0,
      clientX: x,
      clientY: y,
    });
    Object.defineProperties(event, {
      pointerType: { value: 'pen' },
      pointerId: { value: 1 },
      isPrimary: { value: true },
    });
    target.dispatchEvent(event);
    return event;
  }
  function gesture(target: Element, dx: number, dy: number) {
    pointer(target, 'pointerdown', 100, 150);
    pointer(window, 'pointermove', 100 + dx, 150 + dy);
    pointer(window, 'pointerup', 100 + dx, 150 + dy);
  }
  return { element, onUp, onDown, action, pointer, gesture };
}

it('accepts a swipe on buttons and suppresses its synthetic click while preserving taps', () => {
  const { element, gesture, onUp } = setup();
  const button = element.querySelector('button')!;
  const click = vi.fn();
  button.addEventListener('click', click);
  button.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
  expect(click).toHaveBeenCalledOnce();
  gesture(button, 0, -100);
  expect(onUp).toHaveBeenCalledOnce();
  button.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  expect(click).toHaveBeenCalledOnce();
  // Keyboard clicks remain usable immediately after a gesture.
  button.click();
  expect(click).toHaveBeenCalledTimes(2);
});

it('leaves sliders, horizontal movement, short gestures and cancellations alone', () => {
  const { element, gesture, onUp, onDown, pointer } = setup();
  gesture(element.querySelector('input')!, 0, -100);
  gesture(element, 80, -50);
  gesture(element, 0, -30);
  pointer(element, 'pointerdown', 100, 150);
  pointer(window, 'pointermove', 100, 50);
  pointer(window, 'pointercancel', 100, 50);
  pointer(window, 'pointerup', 100, 50);
  expect(onUp).not.toHaveBeenCalled();
  expect(onDown).not.toHaveBeenCalled();
});

it('preserves downward scrolling away from the top and disables listeners after disposal', () => {
  const { element, gesture, onDown, onUp, action } = setup(false);
  gesture(element, 0, 100);
  expect(onDown).not.toHaveBeenCalled();
  action.update({ enabled: false, onUp, onDown });
  gesture(element, 0, -100);
  expect(onUp).not.toHaveBeenCalled();
  action.update({ enabled: true, onUp, onDown });
  gesture(element, 0, 100);
  expect(onDown).toHaveBeenCalledOnce();
  action.destroy();
  gesture(element, 0, -100);
  expect(onUp).not.toHaveBeenCalled();
});
