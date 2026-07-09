// SPDX-License-Identifier: AGPL-3.0-only

// Same-origin gRPC-Web transport (ADR-001). Session auth rides on
// httpOnly cookies automatically. Tests swap the transport for
// `createRouterTransport` via the provider.
import type { DescService } from "@bufbuild/protobuf";
import { createClient, type Client, type Transport } from "@connectrpc/connect";
import { createGrpcWebTransport } from "@connectrpc/connect-web";
import { createContext, useContext, useMemo, type ReactNode } from "react";

const defaultTransport = createGrpcWebTransport({
  baseUrl: "/",
  // The session rides an httpOnly cookie; send it on every call.
  fetch: (input, init) => fetch(input, { ...init, credentials: "include" }),
});

const TransportContext = createContext<Transport>(defaultTransport);

export function TransportProvider({
  transport,
  children,
}: {
  transport: Transport;
  children: ReactNode;
}) {
  return (
    <TransportContext.Provider value={transport}>
      {children}
    </TransportContext.Provider>
  );
}

export function useClient<T extends DescService>(service: T): Client<T> {
  const transport = useContext(TransportContext);
  return useMemo(() => createClient(service, transport), [service, transport]);
}
