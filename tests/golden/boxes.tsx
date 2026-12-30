import React from 'react';
import { ScrollView, StyleSheet, View } from 'react-native';

export default function App() {
  return (
    <View style={s.screen}>
      <View style={s.row}>
        <View style={[s.box, { backgroundColor: '#ef4444' }]} />
        <View style={[s.box, { backgroundColor: 'rgb(34, 197, 94)', borderRadius: 32 }]} />
        <View style={[s.box, { backgroundColor: '#3b82f6cc', borderTopLeftRadius: 24, borderBottomRightRadius: 24 }]} />
        <View style={[s.box, { borderWidth: 4, borderColor: 'orange', borderRadius: 12 }]} />
      </View>
      <View style={s.row}>
        <View style={[s.box, s.shadow]} />
        <View style={[s.box, { backgroundColor: 'purple', opacity: 0.4 }]} />
        <View style={[s.box, { backgroundColor: 'teal', transform: [{ rotate: '30deg' }] }]} />
        <View style={[s.box, { backgroundColor: 'navy', transform: [{ translateY: 10 }, { scale: 0.5 }] }]} />
      </View>
      <View style={s.row}>
        <View style={[s.box, { overflow: 'hidden', borderRadius: 32, backgroundColor: '#ddd' }]}>
          <View style={{ width: 40, height: 40, backgroundColor: 'crimson' }} />
        </View>
        <View style={s.box}>
          <View style={[s.pin, { left: 0, top: 0, backgroundColor: '#f59e0b', zIndex: 2 }]} />
          <View style={[s.pin, { left: 20, top: 20, backgroundColor: '#0ea5e9', zIndex: 1 }]} />
        </View>
        <View style={[s.box, { borderBottomWidth: 6, borderColor: '#334155', backgroundColor: '#e2e8f0' }]} />
        <ScrollView style={{ width: 64, height: 64, flexGrow: 0, borderRadius: 8, backgroundColor: '#fde68a' }}>
          <View style={{ height: 300, margin: 10, backgroundColor: '#b45309' }} />
        </ScrollView>
      </View>
      <View style={{ flex: 1, flexDirection: 'row', flexWrap: 'wrap', alignContent: 'flex-start', gap: 6 }}>
        {[90, 60, 120, 40, 75, 100, 50].map((w, i) => (
          <View key={i} style={{ width: w, height: 30, borderRadius: 15, backgroundColor: i % 2 ? '#c4b5fd' : '#8b5cf6' }} />
        ))}
      </View>
    </View>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, padding: 14, gap: 16, backgroundColor: 'white' },
  row: { flexDirection: 'row', justifyContent: 'space-between' },
  box: { width: 64, height: 64 },
  shadow: { backgroundColor: 'white', borderRadius: 12, shadowColor: '#000', shadowOpacity: 0.35, shadowRadius: 8, shadowOffset: { width: 0, height: 4 } },
  pin: { position: 'absolute', width: 44, height: 44, borderRadius: 6 },
});
