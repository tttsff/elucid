export const ORDER_ENDPOINT = "/api/orders";

export class OrderClient {
  async createOrder(payload: unknown) {
    return fetch(ORDER_ENDPOINT, {
      method: "POST",
      body: JSON.stringify(payload),
    });
  }
}

export const orderClient = new OrderClient();
