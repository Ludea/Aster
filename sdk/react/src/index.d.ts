import type { ReactNode } from "react";
import type { AsterClient, EventProperties } from "@aster-analytics/browser";

export interface AsterProviderProps {
  client: AsterClient;
  children?: ReactNode;
}

export declare function AsterProvider(props: AsterProviderProps): ReactNode;
export declare function useAster(): AsterClient;
export declare function useTrack(): (
  eventName: string,
  properties?: EventProperties
) => string;
export declare function usePageview(route?: string): void;
