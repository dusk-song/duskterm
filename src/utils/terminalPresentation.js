const TERMINAL_SESSION_PRESENTATIONS = {
  CURRENT: 'current',
  CLASSIC_TABS: 'classic-tabs'
};

function resolveTerminalSessionPresentation(presentation) {
  return presentation === TERMINAL_SESSION_PRESENTATIONS.CLASSIC_TABS
    ? TERMINAL_SESSION_PRESENTATIONS.CLASSIC_TABS
    : TERMINAL_SESSION_PRESENTATIONS.CURRENT;
}

export {
  TERMINAL_SESSION_PRESENTATIONS,
  resolveTerminalSessionPresentation
};

export const SCROLLBACK_OPTIONS = [2000, 10000, 25000, 50000];

export function resolveScrollback(value) {
  const lines = Number(value);
  return SCROLLBACK_OPTIONS.includes(lines) ? lines : 50000;
}
