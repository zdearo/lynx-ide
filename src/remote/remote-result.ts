type Result<T> = { status: "ok"; data: T } | { status: "error"; error: string };

export async function unwrapRemote<T>(request: Promise<Result<T>>): Promise<T> {
  const result = await request;
  if (result.status === "ok") return result.data;
  throw new Error(result.error);
}
