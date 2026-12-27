import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
} from "react";

const AsterContext = createContext(null);

/**
 * Provides an existing Aster browser client to a React component tree.
 * The application owns the client's lifecycle and should call destroy()
 * when the client is no longer needed.
 */
export function AsterProvider({ client, children }) {
  if (
    !client ||
    typeof client.track !== "function" ||
    typeof client.pageview !== "function"
  ) {
    throw new TypeError("AsterProvider requires a valid AsterClient instance");
  }

  return createElement(AsterContext.Provider, { value: client }, children);
}

/** Returns the Aster client from the nearest AsterProvider. */
export function useAster() {
  const client = useContext(AsterContext);
  if (!client) {
    throw new Error("useAster must be used inside an AsterProvider");
  }
  return client;
}

/** Returns a stable callback for tracking custom events. */
export function useTrack() {
  const client = useAster();
  return useCallback(
    (eventName, properties) => client.track(eventName, properties),
    [client],
  );
}

/**
 * Sends a pageview when the component mounts and whenever its route changes.
 * Pass the route path, not the full URL or query string.
 */
export function usePageview(route) {
  const client = useAster();
  useEffect(() => {
    client.pageview(route ? { route } : {});
  }, [client, route]);
}
