// Cliente VS Code do servidor da Nebula (`neb lsp`). O servidor faz o trabalho; aqui só conectamos.
const { workspace, window, commands } = require('vscode');
const { LanguageClient, TransportKind } = require('vscode-languageclient/node');
const { spawn } = require('child_process');
const path = require('path');

let client;
let outputChannel;

function serverCommand() {
	const config = workspace.getConfiguration('nebula');
	// Migração: o padrão antigo era `nebula` (pyneb); o novo é `neb` (rustneb).
	const cmd = config.get('serverCommand', 'neb');
	return cmd === 'nebula' ? 'neb' : cmd;
}

function activate(context) {
	outputChannel = window.createOutputChannel('Nebula LSP');
	const command = serverCommand();
	const args = workspace.getConfiguration('nebula').get('serverArgs', ['lsp']);
	const serverOptions = {
		command,
		args,
		transport: TransportKind.stdio,
		options: { shell: process.platform === 'win32' },
	};
	const clientOptions = {
		documentSelector: [
			{ scheme: 'file', language: 'nebula' },
			{ scheme: 'untitled', language: 'nebula' },
		],
		outputChannel,
	};

	client = new LanguageClient('nebula', 'Nebula', serverOptions, clientOptions);

	const restart = async () => {
		try {
			await client.stop();
		} catch (e) { /* já parado */ }
		client = new LanguageClient('nebula', 'Nebula', serverOptions, clientOptions);
		if (context) context.subscriptions.push(client);
		await client.start().catch((error) => {
			window.showErrorMessage(
				`Não consegui reiniciar o servidor da Nebula (${command} ${args.join(' ')}): ${error.message}`
			);
		});
	};

	client.start().catch((error) => {
		window.showErrorMessage(
			`Não consegui iniciar o servidor da Nebula (${command} ${args.join(' ')}): ${error.message}. ` +
			`Confira se "${command}" está no PATH (instale o rustneb) ou ajuste nebula.serverCommand. ` +
			`Procurado: comando "${command}" no PATH${process.platform === 'win32' ? ' (shell do Windows)' : ''}.`
		);
	});

	// Alias legado: documentações/teclas antigas chamam nebula.restartCommand.
	const disposables = [
		commands.registerCommand('nebula.restartServer', restart),
		commands.registerCommand('nebula.restartCommand', restart),
		commands.registerCommand('nebula.showServerLog', () => outputChannel.show()),
		commands.registerCommand('nebula.runFile', () => runNebCommand('run')),
		commands.registerCommand('nebula.buildExe', () => runNebCommand('build')),
		client,
	];
	if (context) context.subscriptions.push(...disposables);
}

function runNebCommand(verb) {
	const editor = window.activeTextEditor;
	if (!editor || editor.document.languageId !== 'nebula') {
		window.showWarningMessage('Abra um arquivo .neb para executar.');
		return;
	}
	const file = editor.document.fileName;
	const exe = path.join(path.dirname(file), verb === 'build' ? path.basename(file, '.neb') + '.exe' : '');
	const full = verb === 'build' ? `${serverCommand()} build "${file}" -o "${exe}"` : `${serverCommand()} run "${file}"`;
	const term = window.createTerminal('Nebula');
	term.show();
	term.sendText(full);
}

function deactivate() {
	return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
