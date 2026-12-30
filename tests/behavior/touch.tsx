// Rows are 100 high in a 400 high list below a 100 high header.
// @test tap:50,150 expect:last=row0 drag:50,450,50,250,400 expect:last=row0 wait:3000 tap:50,150 absent:last=row0
// @test drag:50,450,50,150,30 wait:3000 tap:50,480 absent:last=none absent:last=row3
// @test hold:50,150,600 expect:last=long0 hold:50,250,300 expect:last=row1
// @test tap:300,150 expect:last=none tap:50,50 expect:last=outer tap:150,50 expect:last=inner
// @test drag:50,150,300,150,200 expect:last=none
// @test drag:50,250,50,-2000,200 wait:3000 tap:50,480 expect:last=row19
import React, { useState } from 'react';
import { Pressable, ScrollView, Text, View } from 'react-native';

const rows = Array.from({ length: 20 }, (_, i) => i);

export default function App() {
  const [last, setLast] = useState('none');
  return (
    <View style={{ flex: 1 }}>
      <Pressable onPress={() => setLast('outer')} style={{ height: 100, paddingLeft: 100 }}>
        <Pressable onPress={() => setLast('inner')} style={{ width: 100, height: 100 }}>
          <Text>inner</Text>
        </Pressable>
      </Pressable>
      <ScrollView style={{ height: 400, flexGrow: 0 }}>
        {rows.map(i => (
          <View key={i} style={{ height: 100, flexDirection: 'row' }}>
            <Pressable style={{ width: 200 }} onPress={() => setLast(`row${i}`)} onLongPress={() => setLast(`long${i}`)}>
              <Text>Row {i}</Text>
            </Pressable>
            <Pressable style={{ flex: 1 }} disabled onPress={() => setLast('disabled')}>
              <Text>off</Text>
            </Pressable>
          </View>
        ))}
      </ScrollView>
      <Text>last={last}</Text>
    </View>
  );
}
