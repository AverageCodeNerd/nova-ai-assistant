/** Keep a user's model choice across refreshes when it is still installed. */
export function selectDefaultModel<T extends { name: string }>(
  models: readonly T[],
  current: string | null | undefined
): string | null {
  if (current && models.some((model) => model.name === current)) {
    return current;
  }
  return models[0]?.name ?? null;
}
