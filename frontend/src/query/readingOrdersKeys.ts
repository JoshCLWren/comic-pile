/* readingOrders query keys (#6897): kept beside queryKeys.ts so readingOrders changes edit only this file. */

export const readingOrdersKeys = {
  all: ['readingOrders'] as const,
  forThread: (threadId: number) => ['readingOrders', 'thread', threadId] as const,
}
