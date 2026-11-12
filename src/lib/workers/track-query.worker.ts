import { TrackIndex, type QueryRequest, type QueryResponse } from '../services/track-query';

const scope = self as unknown as {
  onmessage: ((event: MessageEvent<QueryRequest>) => void) | null;
  postMessage: (message: QueryResponse, transfer: Transferable[]) => void;
};
let index = new TrackIndex([]);
scope.onmessage = ({ data }) => {
  if (data.tracks) index = new TrackIndex(data.tracks);
  const indices = index.query(data.query, data.field, data.order);
  scope.postMessage({ id: data.id, indices }, [indices.buffer]);
};
