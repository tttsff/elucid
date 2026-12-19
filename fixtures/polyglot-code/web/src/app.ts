import { Client, fetchOrder, helper } from "./api";

export function loadOrder(orderId: string): string {
  const client: Client = new Client();
  fetchOrder(orderId);
  helper();
  missingHelper();
  return client.sendOrder(orderId);
}
