import {
  APP_MODE,
  gflApi,
  isTauriRuntime,
  subscribeDeepLinkRecipe,
} from "@gfl/ipc-bridge";

export { APP_MODE, gflApi, isTauriRuntime, subscribeDeepLinkRecipe };

export function isWebRecipeStudio(): boolean {
  return APP_MODE === "web" || !isTauriRuntime();
}
