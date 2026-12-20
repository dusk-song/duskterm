export const TOOLTIP_DELAY = 450;
export const tooltipInteractionKey = Symbol('tooltip-interaction');
export const tooltipTriggerKey = Symbol('tooltip-trigger');

// Only the currently hovered or focused trigger may show a tooltip.
// Clearing the owner also invalidates any delayed open from a previous trigger.
export function createTooltipInteraction() {
  let activeClose = null;

  function dismiss() {
    const close = activeClose;
    activeClose = null;
    close?.();
  }

  return {
    claim(close) {
      if (activeClose === close) return;
      dismiss();
      activeClose = close;
    },
    release(close) {
      if (activeClose === close) activeClose = null;
    },
    owns(close) {
      return activeClose === close;
    },
    dismiss,
  };
}
