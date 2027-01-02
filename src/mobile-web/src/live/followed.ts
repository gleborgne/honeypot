// The views the PC keeps up to date by itself on the live connection: the same closed list as the
// gateway (`live_views.rs`).

const FOLLOWED = /^\/api\/(board|(requests|tasks|chats)\/[^/]+|tasks\/[^/]+\/thread|tasks\/[^/]+\/agents\/[^/]+\/[^/]+)$/;

export function isFollowed(url: string): boolean {
  return FOLLOWED.test(url.split('?')[0]!);
}

export interface NamedView {
  path: string;
  tag: string;
}
