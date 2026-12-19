export class Client {
  sendOrder(orderId: string): string {
    return `order:${orderId}`;
  }
}

export function helper(): string {
  return "helper";
}

export function fetchOrder(orderId: string): string {
  return helper() + orderId;
}
