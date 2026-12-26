/** Puts the service worker of the page in place, or takes it away. Without it
 * the video plays from the server, as if none of this existed. */

/** Its first visit: the video waits for it no longer than this. */
const PATIENCE = 1000;

type Container = Pick<
  ServiceWorkerContainer,
  | 'controller'
  | 'register'
  | 'getRegistration'
  | 'ready'
  | 'addEventListener'
  | 'removeEventListener'
>;

/** Whether the requests of the video come to the page. */
export async function hold(
  container: Container | undefined,
  wanted: boolean,
  patience = PATIENCE,
): Promise<boolean> {
  if (!container) return false;
  try {
    if (!wanted) {
      const old = await container.getRegistration();
      await old?.unregister();
      return false;
    }
    const held = new Promise<boolean>((resolve) => {
      const taken = () => {
        container.removeEventListener('controllerchange', taken);
        resolve(true);
      };
      container.addEventListener('controllerchange', taken);
      setTimeout(() => {
        container.removeEventListener('controllerchange', taken);
        resolve(container.controller !== null);
      }, patience);
    });
    await container.register('worker.js');
    if (container.controller) return true;
    // Already there, for a page that was reloaded without it.
    void container.ready.then(({ active }) => active?.postMessage('claim'));
    return await held;
  } catch {
    // Private browsing, or a policy of the company.
    return false;
  }
}
