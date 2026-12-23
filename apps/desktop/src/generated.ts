// Gerado a partir de crates/app-services. Não editar.

export type BrokerState = "starting" | "active" | "unavailable";

export type AppStatus = { version: string, broker: BrokerState, };
