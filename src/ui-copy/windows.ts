export const windowsCopy = {
  windows: {
    menu: "Window",
    openInNewWindow: "Open in new window",
    moveToWindow: "Move to window",
    mainWindow: "Main window",
    windowNumber: (number: number) => `Window ${number}`,
    showMainWindow: "Show main window",
    showWindow: (number: number) => `Show window ${number}`,
    showWindowLabel: (label: string) => `Show ${label}`,
    returnToMain: "Return to main window",
    moveFailed: "Could not move this to another window",
    showFailed: "Could not show the window",
  },
} as const;
