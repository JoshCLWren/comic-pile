import type { paths } from '../generated/openapi'
import type { ApiRequestConfig, HttpClient } from './httpClient'

type Method = keyof HttpClient
type ApiPath = Extract<keyof paths, `/api/${string}`>
type PathFor<M extends Method> = {
  [P in ApiPath]: undefined extends paths[P][M] ? never : P
}[ApiPath]
type Operation<M extends Method, P extends PathFor<M>> = NonNullable<paths[P][M]>
type PayloadContent<T> = T extends { content: { 'application/json': infer Data } }
  ? Data
  : T extends { content: { 'application/xml': infer Data } }
    ? Data
    : T extends { content: { 'text/plain': infer Data } }
      ? Data
      : void
type Json<T> = PayloadContent<T>
type Input<Op> = (Op extends { parameters: infer Params } ? Omit<Params, 'cookie'> : never) &
  (Op extends { requestBody: infer RequiredBody }
    ? { body: Json<RequiredBody> }
    : Op extends { requestBody?: infer OptionalBody }
      ? { body?: Json<OptionalBody> }
      : { body?: never })
type Responses<Op> = Op extends { responses: infer R } ? R : never
type Payload<R, Family extends string> = {
  [S in keyof R]: S extends number ? `${S}` extends `${Family}${string}` ? PayloadContent<R[S]> : never : never
}[keyof R]

/** Payload type for axios.isAxiosError<OperationError<method, path>>(); no wrapping of rejections. */
export type OperationError<M extends Method, P extends PathFor<M>> =
  Payload<Responses<Operation<M, P>>, '4' | '5'>

type TransportInput = {
  path?: Record<string, string | number>
  query?: object
  header?: Record<string, string>
  body?: unknown
  /** Transport-only options such as `skipAuthRedirect`; never part of the wire contract. */
  config?: ApiRequestConfig
}

/** OpenAPI uses full paths. The registered Axios client supplies the /api base and all interceptors. */
export function typedOperation<M extends Method, P extends PathFor<M>>(
  client: HttpClient,
  method: M,
  path: P,
  input: Input<Operation<M, P>> & TransportInput,
): Promise<Payload<Responses<Operation<M, P>>, '2'>> {
  const url = path.slice('/api'.length).replace(/\{([^}]+)\}/g, (_, key: string) => {
    const value = input.path?.[key]
    if (value === undefined) throw new TypeError(`Missing path parameter: ${key}`)
    return encodeURIComponent(String(value))
  })
  const config: ApiRequestConfig = { ...input.config }
  if (input.query) config.params = input.query
  if (input.header) config.headers = input.header
  const verb: Method = method
  if (verb === 'get') return client.get(url, config)
  if (verb === 'delete') return client.delete(url, { ...config, data: input.body })
  return input.query || input.header || input.config
    ? client[verb](url, input.body, config)
    : client[verb](url, input.body)
}
