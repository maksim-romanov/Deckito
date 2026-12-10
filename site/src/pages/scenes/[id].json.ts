import type { APIRoute, GetStaticPaths } from "astro";
import { sceneData, sceneSummaries } from "../../data/scenes";

export const getStaticPaths: GetStaticPaths = () => sceneSummaries().map(({ id }) => ({ params: { id } }));

export const GET: APIRoute = ({ params }) => {
  const id = params["id"];
  if (!id) return new Response(null, { status: 404 });
  return new Response(JSON.stringify(sceneData(id)), { headers: { "Content-Type": "application/json" } });
};
