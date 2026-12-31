export const inboxCopy = {
  inbox: {
    back: "Back to projects",
    title: "Inbox",
    decision: "Inbox item",
    empty: "Nothing is waiting on you.",
    needsYou: "Needs you",
    review: "Ready to review",
    working: "In progress",
    summary: {
      permission: "Permission request",
      needsYou: "Waiting for your answer",
      done: "Finished its task",
      working: "Working",
    },
    status: {
      permission: "Asks permission",
      needsYou: "Needs you",
      done: "Done",
      working: "Working",
    },
    explain: {
      permission: "",
      needsYou:
        "This agent runs in a terminal, so Lynx can show that it is waiting but cannot answer for you. Reply in its terminal.",
      done: "Look at what it did, then mark it as seen or give it the next task.",
      working: "Nothing to decide yet.",
    },
    held: {
      explain: (repository: string | null, sender: string | null) =>
        `An automated run is waiting for you${
          repository ? `, from ${repository}` : ""
        }${sender ? ` (sent by ${sender})` : ""}. Its sender was not confirmed to have write access, so it did not start by itself.`,
      run: "Run",
      dismiss: "Dismiss",
      failed: "That run is no longer waiting.",
    },
    openAgent: "Open terminal",
    openChannel: "Open channel",
    privateLimit: {
      title: "Two bots are waiting for you",
      explain:
        "They sent each other 10 messages without you. Write to either of them to let them go on.",
      open: "Open private conversation",
    },
    openBot: "Open bot",
    openProject: "Open in project",
    markSeen: "Mark as seen",
    count: (count: number) => `${count} waiting`,
  },
};
