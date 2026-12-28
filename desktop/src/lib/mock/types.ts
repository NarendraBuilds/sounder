/** Handler typing for the mock backend: one function per command, checked for exhaustiveness. */
import type { CommandName, Commands } from "../api";

/** Implementation of one command. */
export type Handler<K extends CommandName> = (args: Commands[K]["args"]) => Commands[K]["result"] | Promise<Commands[K]["result"]>;

/** Handlers for a subset of commands. */
export type HandlerGroup<K extends CommandName> = { [P in K]: Handler<P> };

/** Handlers for every command. */
export type Handlers = HandlerGroup<CommandName>;
