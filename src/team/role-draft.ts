export const ROLE_NAME_LIMIT = 60;
export const ROLE_BODY_LIMIT = 8000;

export function roleBodyTooLong(body: string) {
  return new TextEncoder().encode(body).byteLength > ROLE_BODY_LIMIT;
}
