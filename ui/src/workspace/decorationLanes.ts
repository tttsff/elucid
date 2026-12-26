export type DecorationLaneContext = unknown

export type DecorationLane<T> = {
  id: string
  order: number
  available?: (context: DecorationLaneContext) => boolean
  getDecorations: (context: DecorationLaneContext) => T[]
  onClick?: (item: T, context: DecorationLaneContext) => void
  onKeyDown?: (
    item: T,
    event: KeyboardEvent,
    context: DecorationLaneContext,
  ) => void
}

export class DecorationLaneRegistry<T> {
  private lanes = new Map<string, DecorationLane<T>>()

  register(lane: DecorationLane<T>): () => void {
    if (this.lanes.has(lane.id)) {
      throw new Error(`decoration lane already registered: ${lane.id}`)
    }
    this.lanes.set(lane.id, lane)
    return () => this.unregister(lane.id)
  }

  unregister(id: string): boolean {
    return this.lanes.delete(id)
  }

  availableLanes(context?: DecorationLaneContext): DecorationLane<T>[] {
    return [...this.lanes.values()]
      .filter((lane) => lane.available?.(context) ?? true)
      .sort((left, right) => left.order - right.order)
  }

  compose(context: DecorationLaneContext): T[] {
    return this.availableLanes(context).flatMap((lane) =>
      lane.getDecorations(context),
    )
  }

  click(item: T, laneId: string, context: DecorationLaneContext): boolean {
    const lane = this.lanes.get(laneId)
    if (!lane?.onClick || !(lane.available?.(context) ?? true)) return false
    lane.onClick(item, context)
    return true
  }

  keyDown(
    item: T,
    laneId: string,
    event: KeyboardEvent,
    context: DecorationLaneContext,
  ): boolean {
    const lane = this.lanes.get(laneId)
    if (!lane?.onKeyDown || !(lane.available?.(context) ?? true)) return false
    lane.onKeyDown(item, event, context)
    return true
  }
}
