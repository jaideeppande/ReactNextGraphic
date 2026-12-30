import React from 'react';
import { Image, StyleSheet, Text, View } from 'react-native';

export default function App() {
  return (
    <View style={s.screen}>
      <Text style={{ fontSize: 28, fontWeight: '700' }}>Bold heading</Text>
      <Text style={s.body}>
        Regular, <Text style={{ fontWeight: '600' }}>semibold</Text>, <Text style={{ fontStyle: 'italic', color: '#2563eb' }}>italic blue</Text> and{' '}
        <Text style={{ textDecorationLine: 'underline' }}>underlined</Text> runs wrap together across lines.
      </Text>
      <Text numberOfLines={2} style={[s.body, s.card]}>
        This paragraph is limited to two lines, so whatever does not fit in the box is cut and ends with an ellipsis instead.
      </Text>
      <Text style={[s.body, { textAlign: 'center' }]}>centered</Text>
      <Text style={[s.body, { textAlign: 'right', letterSpacing: 3, textTransform: 'uppercase' }]}>spaced</Text>
      <Text style={[s.body, { lineHeight: 34, color: '#16a34a' }]}>Tall lines{'\n'}Añejo, Größe, Čeština, Ελλάδα</Text>
      <View style={{ flexDirection: 'row', gap: 12 }}>
        <Image source={require('../../examples/tasks/assets/logo.png')} style={s.image} />
        <Image source={require('../../examples/tasks/assets/logo.png')} style={[s.image, { width: 120 }]} resizeMode="contain" />
        <Image source={require('../../examples/tasks/assets/logo.png')} style={[s.image, { width: 90, borderRadius: 32 }]} />
      </View>
    </View>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, padding: 16, gap: 12, backgroundColor: '#f8fafc' },
  body: { fontSize: 16, color: '#0f172a' },
  card: { padding: 10, borderRadius: 8, backgroundColor: '#e2e8f0' },
  image: { width: 64, height: 64, backgroundColor: '#cbd5e1' },
});
