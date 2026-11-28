/** Tiny app-level context shared between main.js and the pages (avoids globals). */
export const app = {
  navigate: () => {},
  refreshSnapshot: async () => {},
  openPage: () => {},
};

export function installAppContext(context) {
  Object.assign(app, context);
}
