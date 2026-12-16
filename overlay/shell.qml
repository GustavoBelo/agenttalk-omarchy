import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    property string state: "starting"
    property string approvalUrl: ""
    property string errorText: ""
    property bool closing: false

    readonly property string badgeText: Quickshell.env("AGENTTALK_BADGE") || "A"
    readonly property bool usePortuguese: {
        const lang = (Quickshell.env("AGENTTALK_LANG") || Quickshell.env("LANG") || "").toLowerCase();
        return lang.startsWith("pt");
    }
    readonly property string statusText: {
        if (usePortuguese) {
            switch (state) {
                case "listening": return "Ouvindo"
                case "processing": return "Processando"
                case "speaking": return "Falando"
                case "authorize": return "Autorizar"
                case "error": return "Sessão fechada"
                case "closing": return "Encerrando"
                default: return "Iniciando"
            }
        }
        switch (state) {
            case "listening": return "Listening"
            case "processing": return "Processing"
            case "speaking": return "Speaking"
            case "authorize": return "Authorize"
            case "error": return "Session closed"
            case "closing": return "Closing"
            default: return "Starting"
        }
    }

    function normalizeState(raw: string): string {
        switch (raw) {
            case "thinking": return "processing"
            case "replying": return "speaking"
            default: return raw
        }
    }

    function closeOverlay(): void {
        if (closing)
            return;
        closing = true;
        state = "closing";
        if (engine.running)
            engine.signal(15);
        else
            Qt.quit();
    }

    IpcHandler {
        target: "agenttalk"
        function toggle(): void { root.closeOverlay(); }
        function close(): void { root.closeOverlay(); }
        function status(): string {
            return JSON.stringify({
                running: true,
                state: root.state,
                label: root.statusText,
                message: root.errorText,
                closing: root.closing
            });
        }
        function setState(newState: string, message: string): void {
            if (root.closing)
                return;
            root.state = root.normalizeState(newState);
            root.errorText = message || "";
        }
    }

    Process {
        id: engine
        command: [Quickshell.env("AGENTTALK_OVERLAY_BIN") || (Quickshell.shellDir + "/../bin/agenttalk-overlay"), "--run"]
        running: Quickshell.env("AGENTTALK_OVERLAY_PREVIEW") !== "1"
        stdout: SplitParser {
            onRead: line => {
                if (root.closing)
                    return;
                try {
                    const event = JSON.parse(line);
                    if (!event.state)
                        return;
                    const next = root.normalizeState(event.state);
                    root.state = next;
                    root.approvalUrl = event.url || "";
                    root.errorText = event.message || "";
                    if (next === "closing")
                        Qt.quit();
                } catch (err) {
                    console.warn("AgentTalk: invalid state event");
                }
            }
        }
        onExited: {
            if (root.closing || root.state === "closing") {
                Qt.quit();
            } else if (root.state !== "error") {
                root.state = "error";
                root.errorText = root.usePortuguese
                    ? "Abra o AgentTalk novamente pelo atalho."
                    : "Open AgentTalk again using the shortcut.";
            }
        }
    }

    PanelWindow {
        anchors { top: true; right: true }
        margins { top: 44; right: 22 }
        screen: Quickshell.screens.find(s => s.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "agenttalk-overlay"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        color: "transparent"
        implicitWidth: root.errorText ? 216 : 124
        implicitHeight: root.errorText ? 112 : 76
        mask: Region { item: root.approvalUrl ? authorize : null }

        Column {
            anchors.fill: parent
            spacing: 4

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 44
                height: 44
                radius: 22
                color: root.state === "listening" ? "#0c604a"
                    : root.state === "speaking" ? "#0f5278"
                    : root.state === "error" ? "#8f374a"
                    : root.state === "processing" ? "#503ccc"
                    : "#3a3466"
                border.width: 2
                border.color: root.state === "listening" ? "#66e4b8"
                    : root.state === "speaking" ? "#7ad7ff"
                    : root.state === "error" ? "#ff9ba9"
                    : root.state === "processing" ? "#bdb5ff"
                    : "#a9a2d6"

                Text {
                    anchors.centerIn: parent
                    text: root.badgeText
                    color: "#ffffff"
                    font.pixelSize: 20
                    font.weight: Font.DemiBold
                }
            }

            Rectangle {
                id: authorize
                anchors.horizontalCenter: parent.horizontalCenter
                width: label.implicitWidth + 16
                height: 24
                radius: 12
                color: root.approvalUrl ? "#503ccc" : "#ec171727"

                Text {
                    id: label
                    anchors.centerIn: parent
                    text: root.statusText
                    color: "#f5f3ff"
                    font.pixelSize: 13
                    font.weight: Font.Medium
                }

                MouseArea {
                    anchors.fill: parent
                    enabled: root.approvalUrl.length > 0
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        const url = root.approvalUrl;
                        root.approvalUrl = "";
                        root.state = "starting";
                        Qt.openUrlExternally(url);
                    }
                }
            }

            Text {
                visible: root.errorText.length > 0
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: root.errorText
                color: "#f5f3ff"
                style: Text.Outline
                styleColor: "#222233"
                font.pixelSize: 11
            }
        }
    }
}
