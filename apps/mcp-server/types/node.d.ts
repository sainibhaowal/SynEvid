// Custom Node.js type declarations to avoid problematic @types/node/ffi.d.ts
// This provides minimal types for node: module imports used in this project

declare module 'node:child_process' {
    export interface SpawnOptions {
        cwd?: string;
        env?: NodeJS.ProcessEnv;
        stdio?: ('pipe' | 'ignore' | 'inherit' | number)[];
        detached?: boolean;
        uid?: number;
        gid?: number;
        shell?: boolean | string;
        windowsVerbatimArguments?: boolean;
        windowsHide?: boolean;
    }

    export interface SpawnReturns<StdoutType, StderrType> {
        pid: number;
        stdout: StdoutType;
        stderr: StderrType;
        stdin: NodeJS.WritableStream | null;
        kill(signal?: string | number): boolean;
        on(event: 'close', listener: (code: number | null, signal: NodeJS.Signals | null) => void): this;
        on(event: 'error', listener: (err: Error) => void): this;
        on(event: 'spawn', listener: () => void): this;
        on(event: 'exit', listener: (code: number | null, signal: NodeJS.Signals | null) => void): this;
        on(event: string | symbol, listener: (...args: unknown[]) => void): this;
    }

    export function spawn(command: string, args?: readonly string[], options?: SpawnOptions): SpawnReturns<NodeJS.ReadableStream, NodeJS.ReadableStream>;
    export function spawnSync(command: string, args?: readonly string[], options?: SpawnOptions & { encoding?: string; maxBuffer?: number; input?: string | Buffer; }): { pid: number; stdout: string | Buffer; stderr: string | Buffer; status: number | null; signal: NodeJS.Signals | null; error: Error | null; };
    export function exec(command: string, options?: { cwd?: string; env?: NodeJS.ProcessEnv; encoding?: string; timeout?: number; maxBuffer?: number; killSignal?: string | number; uid?: number; gid?: number; shell?: string; windowsHide?: boolean; }): Promise<{ stdout: string; stderr: string }>;
    export function execSync(command: string, options?: { cwd?: string; env?: NodeJS.ProcessEnv; encoding?: string; timeout?: number; maxBuffer?: number; killSignal?: string | number; uid?: number; gid?: number; shell?: string; windowsHide?: boolean; }): string | Buffer;
}

declare module 'node:fs' {
    export interface WriteFileOptions {
        encoding?: string | null;
        mode?: number;
        flag?: string;
    }

    export interface ReadFileOptions {
        encoding?: string | null;
        flag?: string;
    }

    export function readFile(path: string | Buffer | URL, options?: ReadFileOptions): Promise<string | Buffer>;
    export function readFileSync(path: string | Buffer | URL, options?: ReadFileOptions): string | Buffer;
    export function writeFile(path: string | Buffer | URL, data: string | Buffer, options?: WriteFileOptions): Promise<void>;
    export function writeFileSync(path: string | Buffer | URL, data: string | Buffer, options?: WriteFileOptions): void;
    export function existsSync(path: string | Buffer | URL): boolean;
    export function mkdirSync(path: string | Buffer | URL, options?: { recursive?: boolean; mode?: number; }): string | undefined;
    export function rmSync(path: string | Buffer | URL, options?: { force?: boolean; maxRetries?: number; recursive?: boolean; retryDelay?: number; }): void;
    export function statSync(path: string | Buffer | URL, options?: { bigint?: boolean; throwIfNoEntry?: boolean; }): { isFile(): boolean; isDirectory(): boolean; isBlockDevice(): boolean; isCharacterDevice(): boolean; isSymbolicLink(): boolean; isFIFO(): boolean; isSocket(): boolean; size: number; };
    export function readdirSync(path: string | Buffer | URL, options?: { encoding?: string; withFileTypes?: boolean; recursive?: boolean; }): string[] | { name: string; isFile(): boolean; isDirectory(): boolean; isBlockDevice(): boolean; isCharacterDevice(): boolean; isSymbolicLink(): boolean; isFIFO(): boolean; isSocket(): boolean; }[];
    export function readFileSync(path: string | Buffer | URL, options?: { encoding?: string | null; flag?: string; }): string | Buffer;
    export const constants: { UV_FS_O_FILEMAP: number; UV_FS_O_RANDOM: number; UV_FS_O_NOATIME: number; UV_FS_O_DSYNC: number; UV_FS_O_SYNC: number; UV_FS_O_DIRECTORY: number; UV_FS_O_NOFOLLOW: number; UV_FS_O_CLOEXEC: number; O_RDONLY: number; O_WRONLY: number; O_RDWR: number; UV_FS_O_CREAT: number; UV_FS_O_EXCL: number; UV_FS_O_TRUNC: number; UV_FS_O_APPEND: number; UV_FS_O_DIRECTORY: number; UV_FS_O_NOFOLLOW: number; UV_FS_O_CLOEXEC: number; UV_FS_O_SYNC: number; UV_FS_O_DSYNC: number; UV_FS_O_RSYNC: number; UV_FS_O_EXLOCK: number; UV_FS_O_SHLOCK: number; };
    export function openSync(path: string | Buffer | URL, flags: string | number, mode?: number): number;
    export function closeSync(fd: number): void;
    export function readSync(fd: number, buffer: Buffer, offset: number, length: number, position: number | null): number;
    export function writeSync(fd: number, buffer: Buffer, offset: number, length: number, position: number | null): number;
    export function fstatSync(fd: number, options?: { bigint?: boolean; }): { isFile(): boolean; isDirectory(): boolean; isBlockDevice(): boolean; isCharacterDevice(): boolean; isSymbolicLink(): boolean; isFIFO(): boolean; isSocket(): boolean; size: number; };
}

declare module 'node:path' {
    export function resolve(...paths: string[]): string;
    export function join(...paths: string[]): string;
    export function dirname(path: string): string;
    export function basename(path: string, ext?: string): string;
    export function extname(path: string): string;
    export function normalize(path: string): string;
    export function isAbsolute(path: string): boolean;
    export function relative(from: string, to: string): string;
    export const sep: string;
    export const delimiter: string;
    export function parse(path: string): { root: string; dir: string; base: string; ext: string; name: string; };
    export function format(pathObject: { root?: string; dir?: string; base?: string; ext?: string; name?: string; }): string;
}

declare module 'node:util' {
    export function promisify<T extends (...args: unknown[]) => unknown>(fn: T): (...args: Parameters<T>) => Promise<Awaited<ReturnType<T>>>;
    export function inspect(object: unknown, options?: { showHidden?: boolean; depth?: number | null; colors?: boolean; customInspect?: boolean; showProxy?: boolean; maxArrayLength?: number; maxStringLength?: number; breakLength?: number; compact?: boolean | number; sorted?: boolean | ((a: string, b: string) => number); getters?: boolean | string; }): string;
    export const types: { isAnyArrayBuffer(value: unknown): value is ArrayBuffer; isArgumentsObject(value: unknown): boolean; isArrayBuffer(value: unknown): boolean; isAsyncFunction(value: unknown): boolean; isBigInt64Array(value: unknown): boolean; isBigUint64Array(value: unknown): boolean; isBooleanObject(value: unknown): boolean; isBoxedPrimitive(value: unknown): boolean; isDataView(value: unknown): boolean; isDate(value: unknown): boolean; isExternal(value: unknown): boolean; isFloat32Array(value: unknown): boolean; isFloat64Array(value: unknown): boolean; isGeneratorFunction(value: unknown): boolean; isGeneratorObject(value: unknown): boolean; isInt8Array(value: unknown): boolean; isInt16Array(value: unknown): boolean; isInt32Array(value: unknown): boolean; isMap(value: unknown): boolean; isMapIterator(value: unknown): boolean; isModuleNamespaceObject(value: unknown): boolean; isNativeError(value: unknown): boolean; isNumberObject(value: unknown): boolean; isPromise(value: unknown): boolean; isProxy(value: unknown): boolean; isRegExp(value: unknown): boolean; isSet(value: unknown): boolean; isSetIterator(value: unknown): boolean; isSharedArrayBuffer(value: unknown): boolean; isStringObject(value: unknown): boolean; isSymbolObject(value: unknown): boolean; isTypedArray(value: unknown): boolean; isUint8Array(value: unknown): boolean; isUint8ClampedArray(value: unknown): boolean; isUint16Array(value: unknown): boolean; isUint32Array(value: unknown): boolean; isWeakMap(value: unknown): boolean; isWeakSet(value: unknown): boolean; isWebAssemblyCompiledModule(value: unknown): boolean; };
}

declare module 'node:os' {
    export function homedir(): string;
    export function tmpdir(): string;
    export function platform(): string;
    export function arch(): string;
    export function cpus(): { model: string; speed: number; times: { user: number; nice: number; sys: number; idle: number; irq: number; } }[];
    export function networkInterfaces(): { [key: string]: { address: string; netmask: string; family: string; mac: string; internal: boolean; cidr: string; }[] };
}

declare module 'node:crypto' {
    export interface Hash {
        update(data: string | Buffer, encoding?: string): Hash;
        digest(encoding?: 'hex' | 'base64' | 'base64url'): string | Buffer;
    }
    export function createHash(algorithm: string): Hash;
    export function randomBytes(size: number): Buffer;
    export function randomUUID(): string;
}

declare module 'node:events' {
    export class EventEmitter {
        on(event: string | symbol, listener: (...args: unknown[]) => void): this;
        emit(event: string | symbol, ...args: unknown[]): boolean;
        off(event: string | symbol, listener: (...args: unknown[]) => void): this;
        once(event: string | symbol, listener: (...args: unknown[]) => void): this;
        removeAllListeners(event?: string | symbol): this;
    }
}