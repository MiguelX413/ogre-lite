"use strict";

const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

async function start() {
    const command = vscode.workspace.getConfiguration("ogre").get("server.path");
    client = new LanguageClient(
        "ogre",
        "Ogre",
        { command, args: ["lsp"] },
        { documentSelector: [{ language: "ogre" }] },
    );
    try {
        await client.start();
    } catch (error) {
        client = undefined;
        vscode.window.showErrorMessage(
            `Can't start \`${command} lsp\`. Install it, or set "ogre.server.path". ${error}`,
        );
    }
}

async function stop() {
    const running = client;
    client = undefined;
    await running?.stop();
}

async function activate(context) {
    context.subscriptions.push(
        vscode.commands.registerCommand("ogre.restartServer", async () => {
            await stop();
            await start();
        }),
    );
    await start();
}

module.exports = { activate, deactivate: stop };
