import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "kaptu.capture"

  property bool popupOpen: false

  function close() {
    popupOpen = false
  }

  function runKaptu(subcommand) {
    root.popupOpen = false
    if (root.bar) {
      root.bar.run("kaptu " + subcommand)
    }
  }

  Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  implicitWidth: root.vertical ? (root.barSize || button.implicitWidth) : button.implicitWidth
  implicitHeight: root.vertical ? button.implicitHeight : (root.barSize || button.implicitHeight)

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰄀"
    active: root.popupOpen
    tooltipText: strings.t("tooltip")
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) {
        root.popupOpen = !root.popupOpen
      } else if (mouseButton === Qt.MiddleButton) {
        root.runKaptu("history")
      } else {
        root.runKaptu("capture")
      }
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Math.max(Style.space(220), menuContentWidth + Style.spacing.popupPadding * 2))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    readonly property real menuContentWidth: Math.max(
      rowCapture.contentWidth,
      rowScroll.contentWidth,
      rowRecord.contentWidth,
      rowOcr.contentWidth,
      rowHistory.contentWidth,
      rowPin.contentWidth,
      rowSettings.contentWidth
    )

    Column {
      id: column
      width: parent.width
      spacing: Style.space(4)

      Item {
        width: parent.width
        height: titleText.implicitHeight + Style.space(6)

        Text {
          id: titleText
          anchors.left: parent.left
          anchors.leftMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          textFormat: Text.PlainText
          text: strings.t("title")
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.subtitle
          font.bold: true
        }

        Text {
          anchors.right: parent.right
          anchors.rightMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          textFormat: Text.PlainText
          text: strings.t("hint.leftClick")
          color: Qt.rgba(
            Commons.Color.popups.text.r,
            Commons.Color.popups.text.g,
            Commons.Color.popups.text.b,
            0.55
          )
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
        }
      }

      PanelSeparator {
        foreground: Commons.Color.popups.text
      }

      PopupMenuRow {
        id: rowCapture
        text: "󰆞  " + strings.t("action.capture")
        onTriggered: root.runKaptu("capture")
      }

      PopupMenuRow {
        id: rowScroll
        text: "󰁅  " + strings.t("action.scroll")
        onTriggered: root.runKaptu("scroll")
      }

      PopupMenuRow {
        id: rowRecord
        text: "󰕧  " + strings.t("action.record")
        onTriggered: root.runKaptu("record")
      }

      PopupMenuRow {
        id: rowOcr
        text: "󰊄  " + strings.t("action.ocr")
        onTriggered: root.runKaptu("ocr")
      }

      PanelSeparator {
        foreground: Commons.Color.popups.text
      }

      PopupMenuRow {
        id: rowHistory
        text: "󰋩  " + strings.t("action.history")
        onTriggered: root.runKaptu("history")
      }

      PopupMenuRow {
        id: rowPin
        text: "󰐃  " + strings.t("action.pin")
        onTriggered: root.runKaptu("pin")
      }

      PanelSeparator {
        foreground: Commons.Color.popups.text
      }

      PopupMenuRow {
        id: rowSettings
        text: "󰒓  " + strings.t("action.settings")
        onTriggered: root.runKaptu("settings")
      }
    }
  }
}
